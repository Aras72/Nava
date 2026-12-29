//! "Check for updates" — queries the GitHub Releases API with WinHTTP (no extra dependencies).
//!
//! GET https://api.github.com/repos/Aras72/Nava/releases/latest with `User-Agent: Nava/<version>`.
//! The response's `tag_name` is compared with this build's version; clicking a "newer version"
//! result simply opens the release page in the default browser (no self-overwrite, no AV flags).

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::state::{AppState, UpdateState};

const API_URL: &str = "https://api.github.com/repos/Aras72/Nava/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/Aras72/Nava/releases/latest";

fn parse_url(url: &str) -> Result<(&str, &str, bool), String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| "bad url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Ok((host, path, scheme.eq_ignore_ascii_case("https")))
}

/// Plain HTTP(S) GET. Returns (status code, body bytes) for any HTTP status.
fn http_get(url: &str, user_agent: &str, accept: &str) -> Result<(u32, Vec<u8>), String> {
    let (host, path, tls) = parse_url(url)?;
    let agent = crate::util::wide(user_agent);
    let whost = crate::util::wide(host);
    let wpath = crate::util::wide(path);
    let headers: Vec<u16> = format!("Accept: {accept}\r\n").encode_utf16().collect();
    unsafe {
        let mut session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
        }
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session, 10000, 10000, 12000, 12000);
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
            w!("GET"),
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
        if let Err(e) = WinHttpSendRequest(request, Some(&headers), None, 0, 0, 0) {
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
            if body.len() > 2_000_000 {
                break;
            }
        }
        close_all(request, connect, session);
        Ok((status, body))
    }
}

// ---------------------------------------------------------------------------
// Minimal JSON helpers (only string fields are needed)
// ---------------------------------------------------------------------------

fn json_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

/// First `"key": "value"` string field in a JSON document.
fn json_string_field(body: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let mut from = 0usize;
    while let Some(rel) = body[from..].find(&needle) {
        let after_key = from + rel + needle.len();
        let rest = body[after_key..].trim_start();
        if let Some(rest) = rest.strip_prefix(':') {
            let v = rest.trim_start();
            if let Some(v) = v.strip_prefix('"') {
                let bytes = v.as_bytes();
                let mut i = 0usize;
                let mut escaped = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == b'"' {
                        return Some(json_unescape(&v[..i]));
                    }
                    i += 1;
                }
                return None;
            }
        }
        from = after_key;
    }
    None
}

/// Semantic version triple from a tag like `v1.2.0` / `1.2.0-rc1` (prerelease suffix ignored).
pub fn parse_version(s: &str) -> (u64, u64, u64) {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next().unwrap_or(s);
    let mut it = core.split('.');
    let major = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    let minor = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    let patch = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

fn check_blocking() -> UpdateState {
    let ua = format!("Nava/{}", env!("CARGO_PKG_VERSION"));
    match http_get(API_URL, &ua, "application/vnd.github+json") {
        Ok((200, body)) => {
            let body = String::from_utf8_lossy(&body);
            let tag = json_string_field(&body, "tag_name").unwrap_or_default();
            let url =
                json_string_field(&body, "html_url").unwrap_or_else(|| RELEASES_PAGE.to_string());
            let ver = tag.trim().trim_start_matches(['v', 'V']).to_string();
            if !ver.is_empty() && is_newer(&ver, env!("CARGO_PKG_VERSION")) {
                UpdateState::Available { version: ver, url }
            } else {
                UpdateState::UpToDate(env!("CARGO_PKG_VERSION").to_string())
            }
        }
        // Repository not public yet (or hidden from the API): point at the releases page instead.
        Ok((404, _)) => UpdateState::SignIn {
            url: RELEASES_PAGE.to_string(),
        },
        Ok(_) => UpdateState::Error,
        Err(_) => UpdateState::Error,
    }
}

/// Run the check on a background thread; the result lands in `state.update`.
pub fn check_async(state: Arc<Mutex<AppState>>) {
    std::thread::spawn(move || {
        let result = check_blocking();
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.update = result;
        st.bump();
    });
}

/// Open a URL in the user's default browser.
pub fn open_url(url: &str) {
    let op = crate::util::wide("open");
    let u = crate::util::wide(url);
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(u.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
