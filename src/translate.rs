//! Direct Speak-to-Translate: Priority #1 is the on-device **tinytranslate** engine
//! (`localtr.rs`, zero network once its model packs are on disk), followed by the optional
//! user-key Gemini model and the free multi-provider online chain, using WinHTTP (no new crates).
//!
//! Providers are tried in order until one answers with a usable translation. The provider that
//! answered successfully last time is cached (`LAST_GOOD_PROVIDER`) and tried FIRST on the next
//! call; the remaining providers follow in the default order below:
//!   0a. Local (tinytranslate, offline) — tried BEFORE any network call when the packs for
//!                       `src -> target` are present in `%APPDATA%\Nava\models\tinytranslate\`;
//!                       provider label `via Local`. Any failure falls straight through.
//!   0. Gemini (optional) POST https://generativelanguage.googleapis.com/v1beta/models/<model>:generateContent?key=<key>
//!                      → only when the user saved their own Gemini API key; the model is
//!                        `GEMINI_MODEL` and the prompt asks for ONLY the idiomatic, spoken-style
//!                        translation (with the last live lines as context). Any failure falls
//!                        straight through to the free chain below, and a short cooldown
//!                        (`GEMINI_COOLDOWN_UNTIL`) skips Gemini for the next calls: 60 s after
//!                        HTTP 429, 180 s after 400/401/403/404, 20 s after a timeout, network
//!                        error or 5xx. Saving a key in Net / AI resets the cooldown.
//!   1. Google (gtx)    GET https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=<target>&dt=t&q=<text>
//!                      → `[[["translated chunk","source",...], ...], ...]`
//!   2. Google (dict)   GET https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl=<target>&q=<text>
//!                      → `[["translated","detected"], ...]` or a flat `["translated", ...]`
//!   3. MyMemory        GET https://api.mymemory.translated.net/get?q=<text>&langpair=<src>|<target>
//!                      → `{"responseData":{"translatedText":"..."},"responseStatus":200, ...}` (no API key)
//!   4. Lingva          GET https://lingva.ml/api/v1/<src>/<target>/<text>
//!                      → `{"translation":"..."}` (public instances, no API key)
//!
//! The transcript's detected source language (`fa`, `en`, `tr`) is passed in so MyMemory / Lingva
//! translate accurately instead of guessing. Every provider gets short timeouts (~3.5 s connect /
//! 4.5 s receive; live subtitles use tight ~2.2 s timeouts) and the whole chain has a hard budget,
//! so a blocked domain falls through quickly and a totally offline machine still fails cleanly.
//!
//! Optional proxy (`proxy=` in settings.ini; blank = direct connection, system proxy as before):
//!   `host:port` · `http://[user:pass@]host:port` · `https://[user:pass@]host:port`
//!       → WinHTTP named proxy (`WINHTTP_ACCESS_TYPE_NAMED_PROXY`, Basic proxy credentials through
//!         `WinHttpSetCredentials`). HTTPS targets tunnel through the proxy with CONNECT as usual.
//!   `socks5://[user:pass@]host:port` · `socks5h://…` · `socks://…`
//!   `tg://socks?server=…&port=…&user=…&pass=…` · `tg://http?server=…&port=…`
//!       → WinHTTP cannot speak SOCKS5, so these go through the built-in Windows `curl.exe`
//!         (`%SystemRoot%\System32\curl.exe`, shipped with Windows 10 1803+ / Windows 11) using
//!         `socks5h://` (remote DNS) and the Windows Schannel TLS stack. No bundled core, no new crate.
//!
//! Never any audio: only the transcript text leaves the machine, and only when the user holds the
//! separate Translate hotkey.

use std::ffi::c_void;
use std::io::Write;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const MAX_BODY: usize = 512 * 1024;
/// Per-provider timeouts for standard (dictation) translation (WinHTTP: resolve/connect/send/receive;
/// curl: connect/--max-time).
const CONNECT_TIMEOUT_MS: i32 = 3500;
const SEND_TIMEOUT_MS: i32 = 3500;
const RECEIVE_TIMEOUT_MS: i32 = 4500;
/// Hard cap for trying the whole provider chain once: translation must never hang dictation.
const TOTAL_BUDGET: Duration = Duration::from_millis(14000);
/// Live subtitles: tight per-provider timeouts (~2.2 s) so a slow or rate-limited provider
/// never holds the next subtitle behind the video.
const LIVE_CONNECT_TIMEOUT_MS: i32 = 2200;
const LIVE_SEND_TIMEOUT_MS: i32 = 2200;
const LIVE_RECEIVE_TIMEOUT_MS: i32 = 2200;
/// Hard cap for one live-subtitle translation across the whole provider chain.
const LIVE_TOTAL_BUDGET: Duration = Duration::from_millis(6000);
/// CreateProcess flag: never flash a console window when spawning curl.exe.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Default Gemini model for the optional user-key AI translation path: Gemini 3.5 Flash-Lite is
/// fast (best for live subtitles) and has a much higher free-tier quota than the full Flash models.
/// `gemini-2.0-flash` was shut down in June 2026 and `gemini-2.5-flash` now routes to this model.
pub const GEMINI_MODEL: &str = "gemini-3.5-flash-lite";
/// Hard cap for the optional Gemini attempt in live subtitles (~3 s) and speak-to-translate (~5 s).
const GEMINI_LIVE_BUDGET: Duration = Duration::from_millis(3000);
const GEMINI_STANDARD_BUDGET: Duration = Duration::from_millis(5000);
/// Gemini cooldown lengths (seconds) by failure class.
const GEMINI_COOLDOWN_QUOTA_SECS: u64 = 60; // HTTP 429: rate / quota limit
const GEMINI_COOLDOWN_AUTH_SECS: u64 = 180; // 400/401/403/404: bad or revoked key, missing model
const GEMINI_COOLDOWN_TRANSIENT_SECS: u64 = 20; // timeout, network / proxy error, 5xx

/// Epoch-seconds timestamp until which Gemini is skipped (`0` = no cooldown). A failed Gemini
/// call still falls through to the free chain immediately; the cooldown only stops the next
/// sentences from paying for the same broken key / exhausted quota again.
static GEMINI_COOLDOWN_UNTIL: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Proxy configuration
// ---------------------------------------------------------------------------

/// How translation traffic reaches the internet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyKind {
    /// No proxy configured: WinHTTP automatic/system proxy, falling back to WinHTTP defaults.
    Direct,
    /// HTTP or HTTPS proxy handled by WinHTTP (`WINHTTP_ACCESS_TYPE_NAMED_PROXY`).
    Http,
    /// SOCKS5 proxy handled by the built-in Windows curl.exe (`socks5h://…`).
    Socks5,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyConfig {
    pub kind: ProxyKind,
    /// WinHTTP proxy name (`http://host:port` / `https://host:port`) or curl URL (`socks5h://host:port`).
    pub proxy_url: String,
    pub user: Option<String>,
    pub pass: Option<String>,
}

impl ProxyConfig {
    fn direct() -> Self {
        Self {
            kind: ProxyKind::Direct,
            proxy_url: String::new(),
            user: None,
            pass: None,
        }
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn join_host_port(host: &str, port: &str) -> Result<String, String> {
    let host = host.trim();
    let p: u32 = port
        .trim()
        .parse()
        .map_err(|_| "proxy: port must be a number".to_string())?;
    if host.is_empty() {
        return Err("proxy: missing host".into());
    }
    if host.chars().any(|c| c.is_whitespace() || c == '/' || c == '@') {
        return Err("proxy: invalid host".into());
    }
    if p == 0 || p > 65535 {
        return Err("proxy: port out of range".into());
    }
    Ok(format!("{host}:{p}"))
}

/// Parse the optional proxy setting the user typed in the window.
/// Blank → direct connection. Accepts `host:port`, `[user:pass@]host:port`, `http://…`,
/// `https://…`, `socks5://…`, `socks5h://…`, `socks://…`, `tg://socks?server=…&port=…&user=…&pass=…`
/// and `tg://http?server=…&port=…`.
pub fn parse_proxy(raw: &str) -> Result<ProxyConfig, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(ProxyConfig::direct());
    }
    let lower = s.to_ascii_lowercase();

    // Telegram "share proxy" links: tg://socks?server=…&port=…&user=…&pass=…
    if lower.starts_with("tg://") {
        let rest = &s[5..];
        let Some((path, query)) = rest.split_once('?') else {
            return Err("proxy: tg:// link needs ?server=…&port=…".into());
        };
        let path = path.trim_end_matches('/').to_ascii_lowercase();
        if path != "socks" && path != "http" {
            return Err("proxy: unsupported tg:// proxy type (use tg://socks or tg://http)".into());
        }
        let (mut server, mut port, mut user, mut pass) = (String::new(), String::new(), String::new(), String::new());
        for pair in query.split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let v = percent_decode(v.trim());
            match k.trim().to_ascii_lowercase().as_str() {
                "server" | "host" => server = v,
                "port" => port = v,
                "user" | "username" => user = v,
                "pass" | "password" | "secret" => pass = v,
                _ => {}
            }
        }
        if server.trim().is_empty() || port.trim().is_empty() {
            return Err("proxy: tg:// link is missing server or port".into());
        }
        let hostport = join_host_port(&server, &port)?;
        let kind = if path == "socks" {
            ProxyKind::Socks5
        } else {
            ProxyKind::Http
        };
        let proxy_url = if kind == ProxyKind::Socks5 {
            format!("socks5h://{hostport}")
        } else {
            format!("http://{hostport}")
        };
        return Ok(ProxyConfig {
            kind,
            proxy_url,
            user: (!user.is_empty()).then_some(user),
            pass: (!pass.is_empty()).then_some(pass),
        });
    }

    // `scheme://rest` or a bare `host:port` (treated as an HTTP proxy).
    let (scheme, rest) = match s.split_once("://") {
        Some((sch, rest)) => (sch.to_ascii_lowercase(), rest),
        None => ("http".to_string(), s),
    };
    let kind = match scheme.as_str() {
        "http" | "https" => ProxyKind::Http,
        "socks5" | "socks5h" | "socks" => ProxyKind::Socks5,
        _ => return Err("proxy: unsupported scheme (use http://, https:// or socks5://)".into()),
    };
    let rest = rest.trim_end_matches('/');
    let (creds, hostport_raw) = match rest.rsplit_once('@') {
        Some((c, h)) => (Some(c), h),
        None => (None, rest),
    };
    // Ignore anything after a path (e.g. http://host:8080/path).
    let hostport_raw = hostport_raw.split('/').next().unwrap_or("");
    let Some((host, port)) = hostport_raw.rsplit_once(':') else {
        return Err("proxy: expected host:port".into());
    };
    let hostport = join_host_port(host, port)?;
    let (user, pass) = match creds {
        Some(c) => match c.split_once(':') {
            Some((u, p)) => Some((percent_decode(u), Some(percent_decode(p)))),
            None => Some((percent_decode(c), None)),
        }
        .map(|(u, p)| (Some(u), p))
        .unwrap_or((None, None)),
        None => (None, None),
    };
    let proxy_url = match (kind, scheme.as_str()) {
        (ProxyKind::Socks5, _) => format!("socks5h://{hostport}"),
        (ProxyKind::Http, "https") => format!("https://{hostport}"),
        _ => format!("http://{hostport}"),
    };
    Ok(ProxyConfig {
        kind,
        proxy_url,
        user,
        pass,
    })
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn parse_url(url: &str) -> Result<(&str, &str, bool), String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| "bad url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Ok((host, path, scheme.eq_ignore_ascii_case("https")))
}

/// One HTTPS GET through the configured route. Returns (status code, body) for any HTTP status;
/// a network-level failure (offline, DNS, timeout, bad proxy) is an `Err`.
fn http_get(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
) -> Result<(u32, Vec<u8>), String> {
    http_request(url, user_agent, proxy, None, connect_ms, send_ms, receive_ms)
}

/// One HTTPS POST (JSON body) through the same route as `http_get`.
fn http_post(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    body: &[u8],
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
) -> Result<(u32, Vec<u8>), String> {
    http_request(url, user_agent, proxy, Some(body), connect_ms, send_ms, receive_ms)
}

fn http_request(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    body: Option<&[u8]>,
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
) -> Result<(u32, Vec<u8>), String> {
    net_fetch(
        url,
        user_agent,
        proxy,
        body,
        "",
        connect_ms,
        send_ms,
        receive_ms,
        MAX_BODY,
    )
}

/// General-purpose GET/POST through the configured route (WinHTTP, or curl.exe for SOCKS5)
/// with optional extra request headers (`Name: value\r\n…`) and a caller-chosen response size
/// limit. Used by the YouTube caption fetcher, which needs browser-like headers and larger
/// responses (the watch page is ~1.5 MB).
#[allow(clippy::too_many_arguments)]
pub(crate) fn net_fetch(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    body: Option<&[u8]>,
    extra_headers: &str,
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
    max_body: usize,
) -> Result<(u32, Vec<u8>), String> {
    match proxy.kind {
        ProxyKind::Socks5 => curl_request(
            url,
            user_agent,
            proxy,
            body,
            extra_headers,
            connect_ms,
            receive_ms,
            max_body,
        ),
        _ => winhttp_request(
            url,
            user_agent,
            proxy,
            body,
            extra_headers,
            connect_ms,
            send_ms,
            receive_ms,
            max_body,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn winhttp_request(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    body: Option<&[u8]>,
    extra_headers: &str,
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
    max_body: usize,
) -> Result<(u32, Vec<u8>), String> {
    let (host, path, tls) = parse_url(url)?;
    let agent = crate::util::wide(user_agent);
    let whost = crate::util::wide(host);
    let wpath = crate::util::wide(path);
    let wproxy = crate::util::wide(&proxy.proxy_url);
    let wuser = proxy.user.as_deref().map(crate::util::wide);
    let wpass = if wuser.is_some() {
        Some(crate::util::wide(proxy.pass.as_deref().unwrap_or("")))
    } else {
        None
    };
    let eh_lower = extra_headers.to_ascii_lowercase();
    let mut header_str = String::new();
    if body.is_some() && !eh_lower.contains("content-type:") {
        header_str.push_str("Content-Type: application/json\r\n");
    }
    if !eh_lower.contains("accept:") {
        header_str.push_str("Accept: application/json\r\n");
    }
    header_str.push_str(extra_headers);
    let headers: Vec<u16> = header_str.encode_utf16().collect();
    unsafe {
        let mut session = if proxy.kind == ProxyKind::Http {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                PCWSTR(wproxy.as_ptr()),
                PCWSTR::null(),
                0,
            )
        } else {
            let mut s = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if s.is_null() {
                s = WinHttpOpen(
                    PCWSTR(agent.as_ptr()),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                );
            }
            s
        };
        if session.is_null() {
            return Err(if proxy.kind == ProxyKind::Http {
                "proxy: WinHttpOpen failed".into()
            } else {
                "WinHttpOpen failed".into()
            });
        }
        // resolve, connect, send, receive — all short: a failed translation must never hang dictation.
        let _ = WinHttpSetTimeouts(
            session,
            connect_ms,
            connect_ms,
            send_ms,
            receive_ms,
        );
        if proxy.kind == ProxyKind::Http {
            if let (Some(u), Some(p)) = (wuser.as_ref(), wpass.as_ref()) {
                if let Err(e) = WinHttpSetCredentials(
                    session,
                    WINHTTP_AUTH_TARGET_PROXY,
                    WINHTTP_AUTH_SCHEME_BASIC.0,
                    PCWSTR(u.as_ptr()),
                    PCWSTR(p.as_ptr()),
                    std::ptr::null_mut(),
                ) {
                    let _ = WinHttpCloseHandle(session);
                    return Err(format!("proxy: WinHttpSetCredentials failed: {e}"));
                }
            }
        }
        let port: u16 = if tls { INTERNET_DEFAULT_HTTPS_PORT } else { 80 };
        let connect = WinHttpConnect(session, PCWSTR(whost.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpConnect failed".into());
        }
        let flags = if tls {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(
            connect,
            if body.is_some() { w!("POST") } else { w!("GET") },
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed".into());
        }
        let close_all = |request: *mut c_void, connect: *mut c_void, session: *mut c_void| {
            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        let send_res = match body {
            Some(b) => WinHttpSendRequest(
                request,
                Some(&headers),
                Some(b.as_ptr() as *const c_void),
                b.len() as u32,
                b.len() as u32,
                0,
            ),
            None => WinHttpSendRequest(request, Some(&headers), None, 0, 0, 0),
        };
        if let Err(e) = send_res {
            close_all(request, connect, session);
            return Err(format!("WinHttpSendRequest: {e}"));
        }
        if let Err(e) = WinHttpReceiveResponse(request, std::ptr::null_mut()) {
            close_all(request, connect, session);
            return Err(format!("WinHttpReceiveResponse: {e}"));
        }
        let mut status: u32 = 0;
        let mut len: u32 = 4;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        );
        let mut body: Vec<u8> = Vec::new();
        if status == 200 {
            loop {
                let mut chunk = [0u8; 8192];
                let mut got: u32 = 0;
                if WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut got,
                )
                .is_err()
                {
                    break;
                }
                if got == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..got as usize]);
                if body.len() > max_body {
                    break;
                }
            }
        }
        close_all(request, connect, session);
        let _ = &mut session;
        Ok((status, body))
    }
}

/// `%SystemRoot%\System32\curl.exe` (built into Windows 10 1803+ / Windows 11); PATH as a fallback.
fn curl_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let p = root.join("System32").join("curl.exe");
    if p.exists() {
        p
    } else {
        PathBuf::from("curl.exe")
    }
}

fn curl_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Escape a value for a curl config line (`data = "…"`): backslash, double quote and control
/// characters are escaped so a JSON body survives intact.
fn curl_cfg_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// SOCKS5 route: spawn the built-in Windows curl.exe (`socks5h://`, remote DNS, Schannel TLS).
/// The proxy URL, optional credentials and any POST body are passed through curl's config on
/// stdin so neither the password nor the request body appears on the command line.
fn curl_request(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    body: Option<&[u8]>,
    extra_headers: &str,
    connect_ms: i32,
    receive_ms: i32,
    max_body: usize,
) -> Result<(u32, Vec<u8>), String> {
    let mut cmd = Command::new(curl_exe());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.arg("-q")
        .arg("-s")
        .arg("-S")
        .arg("-K")
        .arg("-")
        .arg("-A")
        .arg(user_agent);
    let eh_lower = extra_headers.to_ascii_lowercase();
    if !eh_lower.contains("accept:") {
        cmd.arg("-H").arg("Accept: application/json");
    }
    if body.is_some() && !eh_lower.contains("content-type:") {
        cmd.arg("-H").arg("Content-Type: application/json");
    }
    for line in extra_headers.split(['\r', '\n']) {
        let line = line.trim();
        if !line.is_empty() {
            cmd.arg("-H").arg(line);
        }
    }
    cmd.arg("--connect-timeout")
        .arg(format!("{:.2}", connect_ms.max(100) as f64 / 1000.0))
        .arg("--max-time")
        .arg(format!("{:.2}", receive_ms.max(100) as f64 / 1000.0))
        .arg("-w")
        .arg("\n%{http_code}");
    // The URL also goes through curl's config on stdin (not the command line): the Gemini key is
    // a query parameter, so it must never show up in a process listing.
    let mut cfg = format!(
        "url = \"{}\"\nproxy = \"{}\"\n",
        curl_quote(url),
        curl_quote(&proxy.proxy_url)
    );
    if let Some(u) = &proxy.user {
        let creds = format!("{}:{}", u, proxy.pass.as_deref().unwrap_or(""));
        cfg.push_str(&format!("proxy-user = \"{}\"\n", curl_quote(&creds)));
    }
    if let Some(b) = body {
        let b = String::from_utf8_lossy(b);
        cfg.push_str(&format!("data = \"{}\"\n", curl_cfg_quote(&b)));
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("proxy: cannot start curl.exe for SOCKS5 ({e})"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("proxy: curl.exe failed ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = err.trim();
        return Err(format!(
            "proxy: {}",
            if msg.is_empty() {
                "curl request failed".to_string()
            } else {
                msg.to_string()
            }
        ));
    }
    let stdout = out.stdout;
    if stdout.len() > max_body + 32 {
        return Err("response too large".into());
    }
    let nl = stdout
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or_else(|| "curl: missing status".to_string())?;
    let status: u32 = std::str::from_utf8(&stdout[nl + 1..])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| "curl: bad status".to_string())?;
    let body = stdout[..nl].to_vec();
    Ok((status, body))
}

fn url_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() * 3);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Minimal JSON reader (strings, numbers, arrays and objects; booleans are skipped)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub(crate) enum Json {
    Str(String),
    Num(f64),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
    Bool(bool),
    Null,
}

impl Json {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub(crate) fn as_num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub(crate) fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            s: s.as_bytes(),
            i: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn literal(&mut self, lit: &[u8]) -> Option<()> {
        if self.s[self.i..].starts_with(lit) {
            self.i += lit.len();
            Some(())
        } else {
            None
        }
    }

    fn skip_number(&mut self) {
        while self.i < self.s.len() {
            let b = self.s[self.i];
            if matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn parse_number(&mut self) -> Option<Json> {
        let start = self.i;
        self.skip_number();
        let s = std::str::from_utf8(&self.s[start..self.i]).ok()?;
        Some(Json::Num(s.parse().unwrap_or(0.0)))
    }

    fn parse_object(&mut self) -> Option<Json> {
        self.i += 1; // '{'
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Some(Json::Obj(items));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek()? != b':' {
                return None;
            }
            self.i += 1;
            let val = self.parse_value()?;
            items.push((key, val));
            self.skip_ws();
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(Json::Obj(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self) -> Option<Json> {
        self.i += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Some(Json::Arr(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(Json::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_value(&mut self) -> Option<Json> {
        self.skip_ws();
        match self.peek()? {
            b'"' => self.parse_string().map(Json::Str),
            b'[' => self.parse_array(),
            b'{' => self.parse_object(),
            b'n' => {
                self.literal(b"null")?;
                Some(Json::Null)
            }
            b't' => {
                self.literal(b"true")?;
                Some(Json::Bool(true))
            }
            b'f' => {
                self.literal(b"false")?;
                Some(Json::Bool(false))
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        if self.i + 4 > self.s.len() {
            return None;
        }
        let hex = std::str::from_utf8(&self.s[self.i..self.i + 4]).ok()?;
        let v = u32::from_str_radix(hex, 16).ok()?;
        self.i += 4;
        Some(v)
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        let mut start = self.i;
        while self.i < self.s.len() {
            let b = self.s[self.i];
            if b == b'"' {
                out.push_str(std::str::from_utf8(&self.s[start..self.i]).ok()?);
                self.i += 1;
                return Some(out);
            }
            if b == b'\\' {
                out.push_str(std::str::from_utf8(&self.s[start..self.i]).ok()?);
                self.i += 1;
                let esc = self.s.get(self.i).copied()?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = self.hex4()?;
                        if (0xD800..0xDC00).contains(&hi) {
                            // UTF-16 surrogate pair: high half followed by \uXXXX low half.
                            if self.s.get(self.i) == Some(&b'\\') && self.s.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                    out.push(char::from_u32(cp)?);
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else if (0xDC00..0xE000).contains(&hi) {
                            out.push('\u{FFFD}');
                        } else {
                            out.push(char::from_u32(hi)?);
                        }
                    }
                    _ => return None,
                }
                start = self.i;
            } else {
                self.i += 1;
            }
        }
        None
    }
}

pub(crate) fn parse_json(text: &str) -> Option<Json> {
    let mut p = Parser::new(text);
    let v = p.parse_value()?;
    p.skip_ws();
    if p.i != p.s.len() {
        return None;
    }
    Some(v)
}

/// `[[["translated chunk","source",...], ...], ...]` → concatenated translated chunks.
fn extract_primary(json: &Json) -> Option<String> {
    let Json::Arr(outer) = json else {
        return None;
    };
    let Some(Json::Arr(chunks)) = outer.first() else {
        return None;
    };
    let mut out = String::new();
    for chunk in chunks {
        if let Json::Arr(parts) = chunk {
            if let Some(Json::Str(s)) = parts.first() {
                out.push_str(s);
            }
        }
    }
    Some(out)
}

/// Google dict fallback: `[["translated","detected"], ...]` pairs or a flat `["translated", ...]`.
fn extract_fallback(json: &Json) -> Option<String> {
    let Json::Arr(outer) = json else {
        return None;
    };
    let mut out = String::new();
    for item in outer {
        match item {
            Json::Arr(parts) => {
                if let Some(Json::Str(s)) = parts.first() {
                    out.push_str(s);
                }
            }
            Json::Str(s) => out.push_str(s),
            _ => {}
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}

fn status_is_ok(v: &Json) -> bool {
    match v {
        Json::Num(n) => (*n - 200.0).abs() < 0.5,
        Json::Str(s) => s.trim() == "200",
        _ => false,
    }
}

/// MyMemory: `{"responseData":{"translatedText":"…"},"responseStatus":200, …}`.
/// Quota / language-pair warnings come back as normal text or a non-200 status; reject both.
fn extract_mymemory(json: &Json) -> Option<String> {
    if let Some(st) = json.get("responseStatus") {
        if !status_is_ok(st) {
            return None;
        }
    }
    let t = json.get("responseData")?.get("translatedText")?.as_str()?;
    let up = t.to_ascii_uppercase();
    if up.contains("MYMEMORY WARNING")
        || up.contains("PLEASE SELECT TWO DISTINCT")
        || up.contains("QUERY LENGTH LIMIT")
    {
        return None;
    }
    Some(t.to_string())
}

/// Lingva: `{"translation":"…"}` (or `{"error":"…"}`).
fn extract_lingva(json: &Json) -> Option<String> {
    if json.get("error").is_some() {
        return None;
    }
    json.get("translation")?.as_str().map(|s| s.to_string())
}

/// Gemini generateContent: `{"candidates":[{"content":{"parts":[{"text":"…"}]}}]}`.
/// An `{"error":{…}}` payload (bad key, quota, blocked) or a missing candidate is rejected; any
/// `thought` parts (internal reasoning) are skipped so only the translation text is returned.
fn extract_gemini(json: &Json) -> Option<String> {
    if json.get("error").is_some() {
        return None;
    }
    let Json::Arr(cands) = json.get("candidates")? else {
        return None;
    };
    let parts = match cands.first()?.get("content")?.get("parts")? {
        Json::Arr(p) => p,
        _ => return None,
    };
    let mut out = String::new();
    for p in parts {
        if matches!(p.get("thought"), Some(Json::Bool(true))) {
            continue;
        }
        if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
            out.push_str(t);
        }
    }
    Some(out)
}

/// Strip what the model was told not to add anyway: code fences, surrounding quotes and stray
/// whitespace around a single-line translation.
fn clean_gemini_output(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("```") {
        // ```text\n…\n``` → drop the fence line and the closing fence
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or("");
        s = body.trim_end().strip_suffix("```").unwrap_or(body).trim();
    }
    for (open, close) in [("\"", "\""), ("«", "»"), ("“", "”")] {
        if let (Some(inner), true) = (s.strip_prefix(open), s.ends_with(close)) {
            if let Some(inner) = inner.strip_suffix(close) {
                let inner = inner.trim();
                if !inner.is_empty() && !inner.contains(open) {
                    s = inner;
                }
            }
        }
    }
    s.trim().to_string()
}

fn lang_name(code: &str) -> &str {
    match code {
        "fa" => "Persian (Farsi)",
        "en" => "English",
        "tr" => "Turkish",
        "auto" => "the target language",
        other => other,
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Minimal generateContent request: a strict system instruction (idiomatic spoken translation
/// only, no quotes / notes / markdown) plus the text to translate and optional previous lines
/// for context. No sampling parameters, so the body stays valid across Gemini model generations.
fn build_gemini_body(text: &str, src: Option<&'static str>, target: &str, context: &[String]) -> String {
    let target_name = lang_name(target);
    let system = format!(
        "You are a translation engine for spoken dictation and live subtitles. Translate the user's line from {} into {}. Output ONLY the natural, idiomatic, spoken-style translation: no quotes, no explanations, no markdown, no notes, no transliteration, no original text. Match the tone and register of the speaker, and make slang and idioms sound native. If the line is already in {}, repeat it unchanged. Translate only the line after 'Line:', using earlier lines only as context.",
        src.map(lang_name).unwrap_or("the source language"),
        target_name,
        target_name
    );
    let mut user = String::new();
    if !context.is_empty() {
        user.push_str("Previous lines:\n");
        for line in context {
            user.push_str("- ");
            user.push_str(line.trim());
            user.push('\n');
        }
    }
    user.push_str("Line: ");
    user.push_str(text.trim());
    format!(
        "{{\"systemInstruction\":{{\"parts\":[{{\"text\":\"{}\"}}]}},\"contents\":[{{\"role\":\"user\",\"parts\":[{{\"text\":\"{}\"}}]}}]}}",
        json_escape(&system),
        json_escape(&user)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReplyKind {
    Primary,
    Fallback,
    MyMemory,
    Lingva,
    Gemini,
}

fn parse_reply_typed(body: &[u8], kind: ReplyKind) -> Result<String, String> {
    let text = std::str::from_utf8(body).map_err(|_| "invalid utf-8".to_string())?;
    let json = parse_json(text).ok_or_else(|| "invalid JSON".to_string())?;
    let out = match kind {
        ReplyKind::Primary => extract_primary(&json),
        ReplyKind::Fallback => extract_fallback(&json),
        ReplyKind::MyMemory => extract_mymemory(&json),
        ReplyKind::Lingva => extract_lingva(&json),
        ReplyKind::Gemini => extract_gemini(&json).map(|s| clean_gemini_output(&s)),
    }
    .ok_or_else(|| "unexpected translation response".to_string())?;
    let out = out.trim().to_string();
    if out.is_empty() {
        Err("empty translation".to_string())
    } else {
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Gemini cooldown
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GeminiFailureKind {
    /// HTTP 429 rate / quota limit.
    Quota,
    /// HTTP 400/401/403/404: bad or revoked key, or a missing model.
    Auth,
    /// Timeout, network / proxy failure or 5xx.
    Transient,
    /// A 200 reply we could not use (malformed JSON, empty candidate, safety block). The next
    /// line may be fine, so this class does not start a cooldown.
    Response,
}

impl GeminiFailureKind {
    fn cooldown_secs(self) -> u64 {
        match self {
            GeminiFailureKind::Quota => GEMINI_COOLDOWN_QUOTA_SECS,
            GeminiFailureKind::Auth => GEMINI_COOLDOWN_AUTH_SECS,
            GeminiFailureKind::Transient => GEMINI_COOLDOWN_TRANSIENT_SECS,
            GeminiFailureKind::Response => 0,
        }
    }
}

fn gemini_failure_for_status(status: u32) -> GeminiFailureKind {
    match status {
        429 => GeminiFailureKind::Quota,
        400 | 401 | 403 | 404 => GeminiFailureKind::Auth,
        _ => GeminiFailureKind::Transient,
    }
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn gemini_cooldown_remaining_at(now: u64) -> u64 {
    GEMINI_COOLDOWN_UNTIL
        .load(AtomicOrdering::Relaxed)
        .saturating_sub(now)
}

/// Skip Gemini until `secs` after `now` (epoch seconds). `secs == 0` leaves the state alone.
fn set_gemini_cooldown_at(secs: u64, now: u64) {
    if secs > 0 {
        GEMINI_COOLDOWN_UNTIL.store(now.saturating_add(secs), AtomicOrdering::Relaxed);
    }
}

fn set_gemini_cooldown(secs: u64) {
    set_gemini_cooldown_at(secs, now_unix_secs());
}

/// Clear the Gemini cooldown: called whenever the user saves or changes `gemini_key` in the
/// Net / AI view so a fresh key is tried on the very next sentence.
pub fn reset_gemini_cooldown() {
    GEMINI_COOLDOWN_UNTIL.store(0, AtomicOrdering::Relaxed);
}

/// Whether this call should attempt Gemini: a key is set and any cooldown has expired.
fn gemini_should_try(key: &str, now: u64) -> bool {
    !key.trim().is_empty() && gemini_cooldown_remaining_at(now) == 0
}

/// Classify one Gemini generateContent answer. Non-200 statuses become a short key-free error
/// plus the cooldown class; a 200 is parsed with the strict Gemini reply parser.
fn gemini_reply_result(status: u32, body: &[u8]) -> Result<String, (GeminiFailureKind, String)> {
    if status != 200 {
        let kind = gemini_failure_for_status(status);
        return Err((kind, format!("Gemini: HTTP {status}")));
    }
    match parse_reply_typed(body, ReplyKind::Gemini) {
        Ok(text) => Ok(text),
        Err(parse_err) => Err((
            GeminiFailureKind::Response,
            format!("Gemini: {}", gemini_response_reason(body, &parse_err)),
        )),
    }
}

/// Short content-free reason why a 200 Gemini reply was unusable (never echoes the response or
/// the API key).
fn gemini_response_reason(body: &[u8], parse_err: &str) -> String {
    let Ok(text) = std::str::from_utf8(body) else {
        return "unexpected response".into();
    };
    let Some(json) = parse_json(text) else {
        if parse_err == "invalid JSON" {
            return "invalid JSON".into();
        }
        return "unexpected response".into();
    };
    if json.get("error").is_some() {
        return "error payload".into();
    }
    let Some(Json::Arr(cands)) = json.get("candidates") else {
        return "unexpected response".into();
    };
    let Some(first) = cands.first() else {
        return "empty candidates".into();
    };
    match first.get("finishReason").and_then(|v| v.as_str()) {
        Some("SAFETY") | Some("RECITATION") | Some("BLOCKLIST") | Some("PROHIBITED_CONTENT")
        | Some("SPII") => "blocked by safety filter".into(),
        _ if parse_err == "empty translation" => "empty translation".into(),
        _ => "unexpected response".into(),
    }
}

// ---------------------------------------------------------------------------
// Provider chain
// ---------------------------------------------------------------------------

/// Provider indexes in the fallback chain (also the values cached in [`LAST_GOOD_PROVIDER`]).
const PROVIDER_GOOGLE: usize = 0;
const PROVIDER_GOOGLE_DICT: usize = 1;
const PROVIDER_MYMEMORY: usize = 2;
const PROVIDER_LINGVA: usize = 3;
const PROVIDER_COUNT: usize = 4;
/// Sentinel: nothing cached yet, so the default fallback order (0..3) applies.
const PROVIDER_NONE: usize = usize::MAX;

/// Index of the provider that answered successfully most recently (`0=google_gtx`,
/// `1=clients5`, `2=mymemory`, `3=lingva`). Every following call tries it FIRST, so a
/// provider that returns 429 or times out once is not paid for again on every sentence —
/// the next translation lands on attempt #1 in ~150–300 ms.
static LAST_GOOD_PROVIDER: AtomicUsize = AtomicUsize::new(PROVIDER_NONE);

/// Provider order for one call: the cached good provider first, then the rest in default order.
fn provider_order() -> [usize; PROVIDER_COUNT] {
    let cached = LAST_GOOD_PROVIDER.load(AtomicOrdering::Relaxed);
    let first = if cached < PROVIDER_COUNT {
        cached
    } else {
        PROVIDER_GOOGLE
    };
    let mut order = [0usize; PROVIDER_COUNT];
    order[0] = first;
    let mut k = 1;
    for i in 0..PROVIDER_COUNT {
        if i != first {
            order[k] = i;
            k += 1;
        }
    }
    order
}

/// Remember which provider just worked (or rotate away from it: the next success overwrites).
fn mark_provider_good(idx: usize) {
    LAST_GOOD_PROVIDER.store(idx, AtomicOrdering::Relaxed);
}

/// Per-provider timeout set (WinHTTP resolve/connect/send/receive).
#[derive(Clone, Copy)]
struct Timeouts {
    connect_ms: i32,
    send_ms: i32,
    receive_ms: i32,
}

impl Timeouts {
    fn standard() -> Self {
        Self {
            connect_ms: CONNECT_TIMEOUT_MS,
            send_ms: SEND_TIMEOUT_MS,
            receive_ms: RECEIVE_TIMEOUT_MS,
        }
    }
    fn live() -> Self {
        Self {
            connect_ms: LIVE_CONNECT_TIMEOUT_MS,
            send_ms: LIVE_SEND_TIMEOUT_MS,
            receive_ms: LIVE_RECEIVE_TIMEOUT_MS,
        }
    }
}

/// A successful translation plus the provider that produced it (shown subtly in the status line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    pub text: String,
    pub provider: &'static str,
}

fn norm_lang(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "fa" | "persian" | "farsi" => Some("fa"),
        "en" | "english" => Some("en"),
        "tr" | "turkish" => Some("tr"),
        _ => None,
    }
}

fn attempt(
    url: &str,
    ua: &str,
    proxy: &ProxyConfig,
    deadline: Instant,
    t: &Timeouts,
) -> Result<(u32, Vec<u8>), String> {
    let now = Instant::now();
    if now >= deadline {
        return Err("timeout".into());
    }
    let left = (deadline - now).as_millis().clamp(100, i32::MAX as u128) as i32;
    let conn = t.connect_ms.min(left).max(100);
    let send = t.send_ms.min(left).max(100);
    let recv = t.receive_ms.min(left).max(100);
    let (status, body) = http_get(url, ua, proxy, conn, send, recv)?;
    if status == 407 && proxy.kind != ProxyKind::Direct {
        return Err("proxy: HTTP 407 proxy authentication required".into());
    }
    Ok((status, body))
}

/// One provider by index. `Err("")` means the provider does not apply to this language pair
/// (source == target), not a failure. `Err("proxy: …")` is fatal and aborts the whole chain.
fn try_provider(
    idx: usize,
    target: &str,
    q: &str,
    src: Option<&'static str>,
    ua: &str,
    proxy: &ProxyConfig,
    deadline: Instant,
    t: &Timeouts,
) -> Result<Translation, String> {
    match idx {
        PROVIDER_GOOGLE => {
            // Google gtx (sl=auto: returns translated chunks plus the detected language).
            let url = format!(
                "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={target}&dt=t&q={q}"
            );
            match attempt(&url, ua, proxy, deadline, t) {
                Ok((200, body)) => match parse_reply_typed(&body, ReplyKind::Primary) {
                    Ok(text) => Ok(Translation {
                        text,
                        provider: "Google",
                    }),
                    Err(_) => Err("Google: unexpected response".into()),
                },
                Ok((code, _)) => Err(format!("Google: HTTP {code}")),
                Err(e) if e.starts_with("proxy:") => Err(e),
                Err(e) => Err(format!("Google: {e}")),
            }
        }
        PROVIDER_GOOGLE_DICT => {
            // Google dict fallback (sl=auto keeps the ["translated","detected"] pair shape).
            let url = format!(
                "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl={target}&q={q}"
            );
            match attempt(&url, ua, proxy, deadline, t) {
                Ok((200, body)) => match parse_reply_typed(&body, ReplyKind::Fallback) {
                    Ok(text) => Ok(Translation {
                        text,
                        provider: "Google dict",
                    }),
                    Err(_) => Err("Google dict: unexpected response".into()),
                },
                Ok((code, _)) => Err(format!("Google dict: HTTP {code}")),
                Err(e) if e.starts_with("proxy:") => Err(e),
                Err(e) => Err(format!("Google dict: {e}")),
            }
        }
        PROVIDER_MYMEMORY => {
            // MyMemory — needs the actual source language (or autodetect when unknown).
            if src.map_or(false, |s| s == target) {
                return Err(String::new());
            }
            let mm_src = src.unwrap_or("autodetect");
            let url = format!(
                "https://api.mymemory.translated.net/get?q={q}&langpair={}",
                url_encode(&format!("{mm_src}|{target}"))
            );
            match attempt(&url, ua, proxy, deadline, t) {
                Ok((200, body)) => match parse_reply_typed(&body, ReplyKind::MyMemory) {
                    Ok(text) => Ok(Translation {
                        text,
                        provider: "MyMemory",
                    }),
                    Err(_) => Err("MyMemory: unexpected response".into()),
                },
                Ok((code, _)) => Err(format!("MyMemory: HTTP {code}")),
                Err(e) if e.starts_with("proxy:") => Err(e),
                Err(e) => Err(format!("MyMemory: {e}")),
            }
        }
        PROVIDER_LINGVA => {
            // Lingva public instances (need the actual source language; "auto" when unknown).
            let lv_src = src.unwrap_or("auto");
            if lv_src == target {
                return Err(String::new());
            }
            let mut last_err = String::from("Lingva: no mirror answered");
            for (host, label) in [
                ("lingva.ml", "Lingva"),
                ("lingva.garudalinux.org", "Lingva (mirror)"),
                ("translate.plausibility.cloud", "Lingva (mirror)"),
            ] {
                let url = format!("https://{host}/api/v1/{lv_src}/{target}/{q}");
                match attempt(&url, ua, proxy, deadline, t) {
                    Ok((200, body)) => match parse_reply_typed(&body, ReplyKind::Lingva) {
                        Ok(text) => {
                            return Ok(Translation {
                                text,
                                provider: label,
                            })
                        }
                        Err(_) => last_err = format!("{label}: unexpected response"),
                    },
                    Ok((code, _)) => last_err = format!("{label}: HTTP {code}"),
                    Err(e) if e.starts_with("proxy:") => return Err(e),
                    Err(e) => last_err = format!("{label}: {e}"),
                }
            }
            Err(last_err)
        }
        _ => Err(String::new()),
    }
}

fn translate_with(
    text: &str,
    src_lang: &str,
    target_lang: &str,
    proxy: &str,
    gemini_key: &str,
    context: &[String],
    t: Timeouts,
    budget: Duration,
    gemini_budget: Duration,
    live: bool,
) -> Result<Translation, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty text".to_string());
    }
    let target = target_lang.trim().to_ascii_lowercase();
    if target.is_empty() {
        return Err("missing target language".to_string());
    }
    let src = norm_lang(src_lang);

    // Priority #1: tinytranslate on-device engine. When the packs for this direction are on
    // disk this returns in ~50–150 ms with zero network; any Err (packs missing, engine busy
    // or load failure) falls straight through to Gemini / the online chain below.
    if let Some(s) = src {
        if s != target.as_str() {
            if let Ok(local_text) = crate::localtr::translate(text, s, &target, live) {
                let local_text = local_text.trim();
                if !local_text.is_empty() {
                    return Ok(Translation {
                        text: local_text.to_string(),
                        provider: "Local",
                    });
                }
            }
        }
    }

    let proxy = parse_proxy(proxy)?;
    let q = url_encode(text);
    let ua = format!("Nava/{}", env!("CARGO_PKG_VERSION"));
    let start = Instant::now();
    let key = gemini_key.trim();
    // Skip Gemini entirely during a cooldown: the free chain then gets the whole budget.
    let use_gemini = gemini_should_try(key, now_unix_secs());
    // The optional Gemini attempt gets its own short slice; the free chain keeps its full budget
    // after it, so a bad key / quota / timeout falls straight through without eating the chain.
    let gemini_deadline = start + gemini_budget;
    let deadline = start + budget + if use_gemini { gemini_budget } else { Duration::ZERO };
    let mut errors: Vec<String> = Vec::new();

    if use_gemini {
        match try_gemini(key, text, &target, src, context, &ua, &proxy, gemini_deadline, t) {
            Ok(tr) => return Ok(tr),
            Err(e) => errors.push(e),
        }
    }

    // Cached good provider first, then the rest in default order. A success promotes that
    // provider for every following call; a failure simply rotates on to the next one.
    for idx in provider_order() {
        match try_provider(idx, &target, &q, src, &ua, &proxy, deadline, &t) {
            Ok(tr) => {
                mark_provider_good(idx);
                return Ok(tr);
            }
            Err(e) if e.is_empty() => {}
            Err(e) if e.starts_with("proxy:") => return Err(e),
            Err(e) => errors.push(e),
        }
    }

    if errors.is_empty() {
        Err("no translation provider available".to_string())
    } else {
        Err(errors.join(" | "))
    }
}

/// Optional user-key Gemini translation: one short generateContent POST through the same
/// HTTP / curl proxy route as the free providers. Any failure is a plain `Err` so the caller
/// keeps going down the free chain.
#[allow(clippy::too_many_arguments)]
fn try_gemini(
    key: &str,
    text: &str,
    target: &str,
    src: Option<&'static str>,
    context: &[String],
    ua: &str,
    proxy: &ProxyConfig,
    deadline: Instant,
    t: Timeouts,
) -> Result<Translation, String> {
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{GEMINI_MODEL}:generateContent?key={}",
        url_encode(key)
    );
    let body = build_gemini_body(text, src, target, context);
    let now = Instant::now();
    if now >= deadline {
        set_gemini_cooldown(GEMINI_COOLDOWN_TRANSIENT_SECS);
        return Err("Gemini: timeout".into());
    }
    let left = (deadline - now).as_millis().clamp(100, i32::MAX as u128) as i32;
    let conn = t.connect_ms.min(left).max(100);
    let send = t.send_ms.min(left).max(100);
    let recv = t.receive_ms.min(left).max(100);
    let (status, resp) = match http_post(&url, ua, proxy, body.as_bytes(), conn, send, recv) {
        Ok(v) => v,
        Err(e) => {
            // Timeout, DNS, TLS or proxy failure: back off briefly so every following line does
            // not wait out the same dead route before falling through to the free chain.
            set_gemini_cooldown(GEMINI_COOLDOWN_TRANSIENT_SECS);
            return Err(format!("Gemini: {e}"));
        }
    };
    if status == 407 && proxy.kind != ProxyKind::Direct {
        set_gemini_cooldown(GEMINI_COOLDOWN_TRANSIENT_SECS);
        return Err("Gemini: HTTP 407 proxy authentication required".into());
    }
    match gemini_reply_result(status, &resp) {
        Ok(text) => Ok(Translation {
            text,
            provider: "Gemini",
        }),
        Err((kind, msg)) => {
            set_gemini_cooldown(kind.cooldown_secs());
            Err(msg)
        }
    }
}

/// Translate `text` into `target_lang` (`"tr"`, `"en"`, `"fa"`), passing the detected source
/// language `src_lang` (`"fa"`, `"en"`, `"tr"`, or empty if unknown) so non-Google providers
/// translate accurately. `proxy` is the raw setting text (blank = direct connection).
/// `gemini_key` is the optional user Gemini API key (blank = free chain only).
/// Blocking; call from the worker thread.
pub fn translate(
    text: &str,
    src_lang: &str,
    target_lang: &str,
    proxy: &str,
    gemini_key: &str,
) -> Result<Translation, String> {
    translate_with(
        text,
        src_lang,
        target_lang,
        proxy,
        gemini_key,
        &[],
        Timeouts::standard(),
        TOTAL_BUDGET,
        GEMINI_STANDARD_BUDGET,
        false,
    )
}

/// Live-subtitles translation: the optional Gemini path first (with the last 1–2 spoken lines as
/// `context`), then the same provider chain and cached good provider with tight ~2.2 s per-provider
/// timeouts and a short overall budget so a hiccup never stalls subtitles behind the video.
/// Blocking; call from the live worker thread.
pub fn translate_live(
    text: &str,
    src_lang: &str,
    target_lang: &str,
    proxy: &str,
    gemini_key: &str,
    context: &[String],
) -> Result<Translation, String> {
    translate_with(
        text,
        src_lang,
        target_lang,
        proxy,
        gemini_key,
        context,
        Timeouts::live(),
        LIVE_TOTAL_BUDGET,
        GEMINI_LIVE_BUDGET,
        true,
    )
}

// ---------------------------------------------------------------------------
// Offline self-checks (run by `--selftest` in CI; no network needed)
// ---------------------------------------------------------------------------

/// Verifies proxy-string parsing and every provider's response parsing without touching the
/// network, so CI catches parser regressions in the Windows binary.
pub fn parser_selftest() -> Result<String, String> {
    fn check(cond: bool, what: &str) -> Result<(), String> {
        if cond {
            Ok(())
        } else {
            Err(format!("translate selftest failed: {what}"))
        }
    }
    let mut count = 0usize;
    let mut ok = |cond: bool, what: &str| -> Result<(), String> {
        count += 1;
        check(cond, what)
    };

    // --- Proxy parsing ---
    let p = parse_proxy("").map_err(|e| format!("translate selftest: {e}"))?;
    ok(p.kind == ProxyKind::Direct && p.proxy_url.is_empty(), "blank proxy = direct")?;

    let p = parse_proxy("127.0.0.1:1080").map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Http && p.proxy_url == "http://127.0.0.1:1080" && p.user.is_none(),
        "host:port = http proxy",
    )?;

    let p = parse_proxy("http://user:p%40ss@proxy.local:8080/")
        .map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Http
            && p.proxy_url == "http://proxy.local:8080"
            && p.user.as_deref() == Some("user")
            && p.pass.as_deref() == Some("p@ss"),
        "http proxy with credentials",
    )?;

    let p = parse_proxy("https://proxy.example:8443").map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Http && p.proxy_url == "https://proxy.example:8443",
        "https proxy",
    )?;

    let p = parse_proxy("socks5://u:p@127.0.0.1:1080").map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Socks5
            && p.proxy_url == "socks5h://127.0.0.1:1080"
            && p.user.as_deref() == Some("u")
            && p.pass.as_deref() == Some("p"),
        "socks5 proxy",
    )?;

    let p = parse_proxy("tg://socks?server=127.0.0.1&port=9050&user=me&pass=secret")
        .map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Socks5
            && p.proxy_url == "socks5h://127.0.0.1:9050"
            && p.user.as_deref() == Some("me")
            && p.pass.as_deref() == Some("secret"),
        "tg://socks link",
    )?;

    let p = parse_proxy("tg://socks?server=1.2.3.4&port=9050").map_err(|e| format!("translate selftest: {e}"))?;
    ok(
        p.kind == ProxyKind::Socks5 && p.proxy_url == "socks5h://1.2.3.4:9050" && p.user.is_none(),
        "tg://socks link without credentials",
    )?;

    ok(parse_proxy("socks5://noport").is_err(), "missing port rejected")?;
    ok(parse_proxy("ftp://1.2.3.4:21").is_err(), "unknown scheme rejected")?;

    // --- Response parsing ---
    let mm = r#"{"responseData":{"translatedText":"Merhaba d\u00fcnya","match":0.85},"responseStatus":200,"matches":[]}"#;
    ok(
        parse_reply_typed(mm.as_bytes(), ReplyKind::MyMemory).ok().as_deref() == Some("Merhaba dünya"),
        "mymemory reply",
    )?;
    let mm_warn = r#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY."},"responseStatus":429}"#;
    ok(
        parse_reply_typed(mm_warn.as_bytes(), ReplyKind::MyMemory).is_err(),
        "mymemory quota warning rejected",
    )?;
    let lv = r#"{"translation":"سلام دنیا"}"#;
    ok(
        parse_reply_typed(lv.as_bytes(), ReplyKind::Lingva).ok().as_deref() == Some("سلام دنیا"),
        "lingva reply",
    )?;
    let lv_err = r#"{"error":"An error occurred while retrieving the translation"}"#;
    ok(
        parse_reply_typed(lv_err.as_bytes(), ReplyKind::Lingva).is_err(),
        "lingva error rejected",
    )?;
    let g1 = r#"[[["سلام","hello",null,null,10],[" دنیا"," world",null,null,10]],null,"en"]"#;
    ok(
        parse_reply_typed(g1.as_bytes(), ReplyKind::Primary).ok().as_deref() == Some("سلام دنیا"),
        "google primary reply",
    )?;
    let g2 = r#"[["Merhaba","en"]]"#;
    ok(
        parse_reply_typed(g2.as_bytes(), ReplyKind::Fallback).ok().as_deref() == Some("Merhaba"),
        "google dict pair reply",
    )?;
    let g3 = r#"["Merhaba"]"#;
    ok(
        parse_reply_typed(g3.as_bytes(), ReplyKind::Fallback).ok().as_deref() == Some("Merhaba"),
        "google dict flat reply",
    )?;

    // --- Gemini generateContent replies ---
    let gm = r#"{"candidates":[{"content":{"parts":[{"text":"سلام دنیا"}],"role":"model"},"finishReason":"STOP"}],"modelVersion":"gemini-3.5-flash-lite"}"#;
    ok(
        parse_reply_typed(gm.as_bytes(), ReplyKind::Gemini).ok().as_deref() == Some("سلام دنیا"),
        "gemini normal reply",
    )?;
    let gm_esc = r#"{"candidates":[{"content":{"parts":[{"text":"He said \"hi\"\nand left"}]}}]}"#;
    ok(
        parse_reply_typed(gm_esc.as_bytes(), ReplyKind::Gemini).ok().as_deref()
            == Some("He said \"hi\"\nand left"),
        "gemini escaped quotes and newlines",
    )?;
    let gm_quote = r#"{"candidates":[{"content":{"parts":[{"text":"\"سلام\""}]}}]}"#;
    ok(
        parse_reply_typed(gm_quote.as_bytes(), ReplyKind::Gemini).ok().as_deref() == Some("سلام"),
        "gemini surrounding quotes stripped",
    )?;
    let gm_thought = r#"{"candidates":[{"content":{"parts":[{"text":"internal reasoning","thought":true},{"text":"Merhaba"}]}}]}"#;
    ok(
        parse_reply_typed(gm_thought.as_bytes(), ReplyKind::Gemini).ok().as_deref() == Some("Merhaba"),
        "gemini thought parts skipped",
    )?;
    let gm_err = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#;
    ok(
        parse_reply_typed(gm_err.as_bytes(), ReplyKind::Gemini).is_err(),
        "gemini error payload rejected",
    )?;
    let gm_empty = r#"{"candidates":[{"finishReason":"SAFETY"}]}"#;
    ok(
        parse_reply_typed(gm_empty.as_bytes(), ReplyKind::Gemini).is_err(),
        "gemini empty candidate rejected",
    )?;

    // --- Gemini request body: context lines included, JSON-escaped, no key inside ---
    let body = build_gemini_body(
        "Say \"what\"?",
        Some("en"),
        "fa",
        &["First line".to_string(), "Second line".to_string()],
    );
    let parsed = parse_json(&body).ok_or_else(|| "gemini body is not valid JSON".to_string())?;
    let user_text = parsed
        .get("contents")
        .and_then(|c| match c {
            Json::Arr(a) => a.first(),
            _ => None,
        })
        .and_then(|c| c.get("parts"))
        .and_then(|p| match p {
            Json::Arr(a) => a.first(),
            _ => None,
        })
        .and_then(|p| p.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or("");
    ok(
        parsed.get("systemInstruction").is_some()
            && user_text.contains("First line")
            && user_text.contains("Second line")
            && user_text.contains("Say \"what\"?")
            && body.contains("Persian"),
        "gemini request body carries context and escapes quotes",
    )?;
    ok(
        GEMINI_MODEL == "gemini-3.5-flash-lite",
        "gemini default model id",
    )?;

    // --- Gemini fallback classification and cooldown ---
    // Every error must be a clean Err so translate_with falls through to the free chain at once;
    // the message must never carry the API key.
    let e = gemini_reply_result(429, b"").unwrap_err();
    ok(
        e.0 == GeminiFailureKind::Quota
            && e.0.cooldown_secs() == 60
            && e.1 == "Gemini: HTTP 429"
            && !e.1.contains("key"),
        "gemini 429 = quota, 60s cooldown, key-free message",
    )?;
    for status in [400u32, 401, 403, 404] {
        let e = gemini_reply_result(status, b"").unwrap_err();
        ok(
            e.0 == GeminiFailureKind::Auth
                && e.0.cooldown_secs() == 180
                && e.1 == format!("Gemini: HTTP {status}"),
            "gemini 4xx auth/key error = 180s cooldown",
        )?;
    }
    for status in [500u32, 503, 408] {
        let e = gemini_reply_result(status, b"").unwrap_err();
        ok(
            e.0 == GeminiFailureKind::Transient && e.0.cooldown_secs() == 20,
            "gemini 5xx/timeout = 20s cooldown",
        )?;
    }
    let e = gemini_reply_result(200, gm_err.as_bytes()).unwrap_err();
    ok(
        e.0 == GeminiFailureKind::Response && e.1 == "Gemini: error payload",
        "gemini 200 error payload rejected without cooldown",
    )?;
    let e = gemini_reply_result(200, gm_empty.as_bytes()).unwrap_err();
    ok(
        e.0 == GeminiFailureKind::Response
            && e.0.cooldown_secs() == 0
            && e.1 == "Gemini: blocked by safety filter",
        "gemini safety block reported and falls back without cooldown",
    )?;
    let e = gemini_reply_result(200, br#"{"candidates":[]}"#).unwrap_err();
    ok(
        e.0 == GeminiFailureKind::Response && e.1 == "Gemini: empty candidates",
        "gemini empty candidates reported",
    )?;
    let e = gemini_reply_result(200, b"not json").unwrap_err();
    ok(
        e.0 == GeminiFailureKind::Response && e.1 == "Gemini: invalid JSON",
        "gemini malformed JSON reported",
    )?;
    ok(
        gemini_reply_result(200, gm.as_bytes()).ok().as_deref() == Some("سلام دنیا"),
        "gemini 200 normal reply succeeds",
    )?;

    // Cooldown state (pure math on epoch seconds, no sleeping).
    reset_gemini_cooldown();
    ok(
        gemini_should_try("test-key", 1_000_000) && !gemini_should_try("   ", 1_000_000),
        "gemini tried only with a key and no cooldown",
    )?;
    set_gemini_cooldown_at(GEMINI_COOLDOWN_QUOTA_SECS, 1_000_000);
    ok(
        gemini_cooldown_remaining_at(1_000_000) == 60
            && gemini_cooldown_remaining_at(1_000_030) == 30
            && !gemini_should_try("test-key", 1_000_030),
        "quota cooldown skips gemini for 60s",
    )?;
    ok(
        gemini_cooldown_remaining_at(1_000_060) == 0
            && gemini_should_try("test-key", 1_000_060),
        "gemini retried after cooldown expires",
    )?;
    reset_gemini_cooldown();
    ok(
        gemini_cooldown_remaining_at(1_000_001) == 0
            && gemini_should_try("test-key", 1_000_001),
        "reset_gemini_cooldown clears the cooldown immediately",
    )?;
    set_gemini_cooldown_at(GEMINI_COOLDOWN_AUTH_SECS, 2_000_000);
    ok(
        gemini_cooldown_remaining_at(2_000_179) == 1
            && gemini_cooldown_remaining_at(2_000_180) == 0,
        "auth cooldown lasts 180s",
    )?;
    set_gemini_cooldown_at(GEMINI_COOLDOWN_TRANSIENT_SECS, 3_000_000);
    ok(
        gemini_cooldown_remaining_at(3_000_019) == 1
            && gemini_cooldown_remaining_at(3_000_020) == 0,
        "transient cooldown lasts 20s",
    )?;
    set_gemini_cooldown_at(0, 4_000_000);
    ok(
        GEMINI_COOLDOWN_UNTIL.load(AtomicOrdering::Relaxed)
            == 3_000_000 + GEMINI_COOLDOWN_TRANSIENT_SECS,
        "response failures do not extend the cooldown",
    )?;
    reset_gemini_cooldown();
    ok(
        gemini_cooldown_remaining_at(now_unix_secs()) == 0,
        "cooldown cleared after selftest",
    )?;

    // --- Cached good provider order ---
    LAST_GOOD_PROVIDER.store(PROVIDER_NONE, AtomicOrdering::Relaxed);
    ok(
        provider_order() == [0, 1, 2, 3],
        "default provider order when nothing is cached",
    )?;
    LAST_GOOD_PROVIDER.store(PROVIDER_MYMEMORY, AtomicOrdering::Relaxed);
    let order = provider_order();
    let mut sorted = order;
    sorted.sort_unstable();
    ok(
        order[0] == PROVIDER_MYMEMORY && sorted == [0, 1, 2, 3],
        "cached provider is tried first and the rest follow without duplicates",
    )?;
    LAST_GOOD_PROVIDER.store(PROVIDER_NONE, AtomicOrdering::Relaxed);

    Ok(format!("translate_parser_ok checks={count}"))
}
