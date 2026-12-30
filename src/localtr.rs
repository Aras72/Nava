//! Local, on-device translation via **tinytranslate** (Apache-2.0, vendored under
//! `vendor/tinytranslate/`). This is Priority #1 for both Speak-to-Translate and live subtitles:
//! once the model packs are on disk, translation needs zero network.
//!
//! ## Packs (`%APPDATA%\Nava\models\tinytranslate\`)
//! tinytranslate is modular: five gzip-compressed packets per source -> target direction
//! (host unzips the `.ttpack.gz` files into `.ttpack`):
//!   - `core.ttpack`          shared upper encoder + lower decoder (once for all languages)
//!   - `<src>.ttpack`         source vocabulary + embeddings
//!   - `<src>_in.ttpack`      source private encoder layers
//!   - `<dst>.ttpack`         target vocabulary + embeddings
//!   - `<dst>_out.ttpack`     target private decoder layers
//! Nava downloads `core` + the three supported languages (`en`, `fa`, `tr`, both directions,
//! 10 files, ~75 MB compressed) in the background the first time a translation is triggered, so
//! startup and offline dictation are never blocked. Downloads respect the same optional proxy
//! setting as the online translation chain (WinHTTP for direct/HTTP/HTTPS, built-in Windows
//! `curl.exe` for SOCKS5).
//!
//! A local backup copy of these exact packs lives in the `models-backup-2026-12` release of
//! this repository as an archive and as the final fallback download URL, so translation keeps
//! working even if the upstream repository disappears.
//!
//! If any pack is missing, corrupt, or loading fails, [`translate`] returns `Err` and the
//! online chain in `translate.rs` (Gemini -> Google gtx -> Google dict -> MyMemory -> Lingva)
//! transparently takes over.

use std::collections::HashMap;
use std::ffi::c_void;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::fs;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use tinytranslate::{SharedCore, TranslateOptions, Translator};
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Upstream `dkaraush/tinytranslate` commit the vendored sources and model packs are pinned to.
pub const TINYTRANSLATE_COMMIT: &str = "7a5531ca12c0712394664dd7dc9f94d888c9a6c5";

/// Download bases, tried in order: pinned upstream commit (reproducible), upstream `main`, then
/// the `models-backup-2026-12` release of this repository (same files archived in the user's
/// own GitHub account, so translation keeps working even if upstream disappears).
const BASES: [&str; 3] = [
    "https://raw.githubusercontent.com/dkaraush/tinytranslate/7a5531ca12c0712394664dd7dc9f94d888c9a6c5/models/",
    "https://raw.githubusercontent.com/dkaraush/tinytranslate/main/models/",
    "https://github.com/Aras72/Nava/releases/download/models-backup-2026-12/",
];

/// All packs required for en/fa/tr translation in both directions: `(download name, local file)`.
/// Ordered so `en <-> fa` becomes usable first (core + en + fa) while `tr` finishes after it.
pub const PACKS: [(&str, &str); 10] = [
    ("core.ttpack.gz", "core.ttpack"),
    ("en.ttpack.gz", "en.ttpack"),
    ("en_in.ttpack.gz", "en_in.ttpack"),
    ("en_out.ttpack.gz", "en_out.ttpack"),
    ("fa.ttpack.gz", "fa.ttpack"),
    ("fa_in.ttpack.gz", "fa_in.ttpack"),
    ("fa_out.ttpack.gz", "fa_out.ttpack"),
    ("tr.ttpack.gz", "tr.ttpack"),
    ("tr_in.ttpack.gz", "tr_in.ttpack"),
    ("tr_out.ttpack.gz", "tr_out.ttpack"),
];

/// CreateProcess flag: never flash a console window when spawning curl.exe.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `%APPDATA%\Nava\models\tinytranslate\` — separate from the tinyasr ASR models in the parent
/// `models\` directory, so existing installs and the repaired-model logic are untouched.
pub fn models_dir() -> PathBuf {
    crate::state::models_dir().join("tinytranslate")
}

fn supported_lang(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" | "english" => Some("en"),
        "fa" | "persian" | "farsi" => Some("fa"),
        "tr" | "turkish" => Some("tr"),
        _ => None,
    }
}

fn file_ready(path: &Path) -> bool {
    fs::metadata(path).map(|m| m.len() > 1024).unwrap_or(false)
}

fn pack_ready(dir: &Path, name: &str) -> bool {
    file_ready(&dir.join(name))
}

/// True when every pack for `src -> target` is on disk (core + source emb/encoder + target emb/decoder).
pub fn pair_ready(dir: &Path, src: &str, target: &str) -> bool {
    let (Some(src), Some(tgt)) = (supported_lang(src), supported_lang(target)) else {
        return false;
    };
    if src == tgt {
        return false;
    }
    pack_ready(dir, "core.ttpack")
        && pack_ready(dir, &format!("{src}.ttpack"))
        && pack_ready(dir, &format!("{src}_in.ttpack"))
        && pack_ready(dir, &format!("{tgt}.ttpack"))
        && pack_ready(dir, &format!("{tgt}_out.ttpack"))
}

/// True when all 10 packs (core + en/fa/tr both directions) are on disk.
pub fn all_ready(dir: &Path) -> bool {
    PACKS.iter().all(|(_, raw)| pack_ready(dir, raw))
}

// ---------------------------------------------------------------------------
// Download (WinHTTP with optional HTTP/HTTPS proxy, or curl.exe for SOCKS5)
// ---------------------------------------------------------------------------

fn split_url(url: &str) -> Result<(&str, &str, bool), String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| "bad url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Ok((host, path, scheme.eq_ignore_ascii_case("https")))
}

struct HttpStream {
    session: *mut c_void,
    connect: *mut c_void,
    request: *mut c_void,
}

impl Read for HttpStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min(u32::MAX as usize) as u32;
        let mut got: u32 = 0;
        unsafe {
            WinHttpReadData(
                self.request,
                buf.as_mut_ptr() as *mut c_void,
                want,
                &mut got,
            )
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        }
        Ok(got as usize)
    }
}

impl Drop for HttpStream {
    fn drop(&mut self) {
        unsafe {
            if !self.request.is_null() {
                let _ = WinHttpCloseHandle(self.request);
            }
            if !self.connect.is_null() {
                let _ = WinHttpCloseHandle(self.connect);
            }
            if !self.session.is_null() {
                let _ = WinHttpCloseHandle(self.session);
            }
        }
    }
}

/// Open a streaming GET through the same proxy route as the online translation chain.
fn open_http_stream(
    url: &str,
    proxy: &crate::translate::ProxyConfig,
    user_agent: &str,
) -> Result<(HttpStream, u64), String> {
    use crate::translate::ProxyKind;
    let (host, path, tls) = split_url(url)?;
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
    let headers: Vec<u16> = "Accept: application/octet-stream\r\n".encode_utf16().collect();
    unsafe {
        let session = if proxy.kind == ProxyKind::Http {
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
        // Generous timeouts for multi-megabyte model downloads (the translation calls keep
        // their own short timeouts; this is a background download only).
        let _ = WinHttpSetTimeouts(session, 15000, 15000, 30000, 60000);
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
        if status == 407 && proxy.kind != ProxyKind::Direct {
            close_all(request, connect, session);
            return Err("proxy: HTTP 407 proxy authentication required".into());
        }
        if status == 404 {
            close_all(request, connect, session);
            return Err("HTTP 404".into());
        }
        if status != 200 {
            close_all(request, connect, session);
            return Err(format!("HTTP {status}"));
        }
        let mut total: u64 = 0;
        let mut len: u32 = 8;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some(&mut total as *mut u64 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        );
        Ok((
            HttpStream {
                session,
                connect,
                request,
            },
            total,
        ))
    }
}

fn cfg_quote(s: &str) -> String {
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

/// `%SystemRoot%\System32\curl.exe` (built into Windows 10 1803+ / Windows 11); PATH fallback.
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

/// curl route for SOCKS5: the URL, proxy and output path go through curl's config on stdin so
/// credentials never appear on the command line.
fn curl_download_to(
    url: &str,
    dest: &Path,
    proxy: &crate::translate::ProxyConfig,
    user_agent: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let mut cmd = Command::new(curl_exe());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd.arg("-q")
        .arg("-s")
        .arg("-S")
        .arg("-L")
        .arg("--fail")
        .arg("--connect-timeout")
        .arg("15")
        .arg("--max-time")
        .arg("300")
        .arg("-A")
        .arg(user_agent)
        .arg("-K")
        .arg("-");
    let mut cfg = format!(
        "url = \"{}\"\nproxy = \"{}\"\noutput = \"{}\"\n",
        cfg_quote(url),
        cfg_quote(&proxy.proxy_url),
        cfg_quote(&dest.to_string_lossy())
    );
    if let Some(u) = &proxy.user {
        let creds = format!("{}:{}", u, proxy.pass.as_deref().unwrap_or(""));
        cfg.push_str(&format!("proxy-user = \"{}\"\n", cfg_quote(&creds)));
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
                "curl download failed".to_string()
            } else {
                msg.to_string()
            }
        ));
    }
    let len = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    progress(len, len);
    Ok(())
}

/// Download `url` into `dest` (a temp `.gz` file), reporting compressed bytes read so far.
fn http_download_to(
    url: &str,
    dest: &Path,
    proxy: &crate::translate::ProxyConfig,
    user_agent: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    if proxy.kind == crate::translate::ProxyKind::Socks5 {
        return curl_download_to(url, dest, proxy, user_agent, progress);
    }
    let (mut stream, total) = open_http_stream(url, proxy, user_agent)?;
    let file = fs::File::create(dest).map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
    let mut writer = BufWriter::new(file);
    let mut buf = [0u8; 32 * 1024];
    let mut read: u64 = 0;
    let mut last = Instant::now() - Duration::from_millis(250);
    loop {
        let n = stream
            .read(&mut buf)
            .map_err(|e| format!("download read: {e}"))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("download write: {e}"))?;
        read += n as u64;
        if last.elapsed() >= Duration::from_millis(150) {
            last = Instant::now();
            progress(read, total);
        }
    }
    writer
        .flush()
        .map_err(|e| format!("download flush: {e}"))?;
    drop(writer);
    if total > 0 && read != total {
        return Err(format!("incomplete download ({read}/{total} bytes)"));
    }
    if read == 0 {
        return Err("empty download".into());
    }
    progress(read, total);
    Ok(())
}

/// Gunzip `gz` into `out` atomically (`.part` then rename), so a crash never leaves a
/// half-written `.ttpack` that looks ready.
fn gunzip_to(gz: &Path, out: &Path) -> Result<(), String> {
    let f = fs::File::open(gz).map_err(|e| format!("open {}: {e}", gz.display()))?;
    let mut dec = GzDecoder::new(f);
    let part = PathBuf::from(format!("{}.part", out.display()));
    let w = fs::File::create(&part).map_err(|e| format!("create {}: {e}", part.display()))?;
    let mut writer = BufWriter::new(w);
    if let Err(e) = std::io::copy(&mut dec, &mut writer) {
        drop(writer);
        let _ = fs::remove_file(&part);
        return Err(format!("decompress error: {e}"));
    }
    if let Err(e) = writer.flush() {
        drop(writer);
        let _ = fs::remove_file(&part);
        return Err(format!("write error: {e}"));
    }
    drop(writer);
    if let Err(e) = fs::rename(&part, out) {
        let _ = fs::remove_file(&part);
        return Err(format!("rename error: {e}"));
    }
    if !file_ready(out) {
        let _ = fs::remove_file(out);
        return Err("decompressed pack is unexpectedly small".into());
    }
    Ok(())
}

/// Download and unpack every missing pack into `dir`. Blocking: run on a background thread in
/// the app (or directly in `--selftest`). `on_progress(file_index, file_count, gz_name, fraction)`.
/// Stops at the first file that cannot be fetched from any base URL.
pub fn ensure_models(
    dir: &Path,
    proxy_raw: &str,
    on_progress: &mut dyn FnMut(usize, usize, &str, f32),
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    if all_ready(dir) {
        return Ok(());
    }
    let proxy = crate::translate::parse_proxy(proxy_raw)?;
    let ua = format!("Nava/{}", env!("CARGO_PKG_VERSION"));
    let n = PACKS.len();
    for (i, (gz_name, raw_name)) in PACKS.iter().enumerate() {
        let out = dir.join(raw_name);
        if file_ready(&out) {
            continue;
        }
        on_progress(i, n, gz_name, 0.0);
        let gz_tmp = dir.join(format!("{gz_name}.part"));
        let mut last_err = String::new();
        let mut ok = false;
        for base in BASES {
            let url = format!("{base}{gz_name}");
            let mut cb = |read: u64, total: u64| {
                let frac = if total > 0 {
                    (read as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                on_progress(i, n, gz_name, frac);
            };
            let attempt = http_download_to(&url, &gz_tmp, &proxy, &ua, &mut cb)
                .and_then(|_| gunzip_to(&gz_tmp, &out));
            match attempt {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) => {
                    last_err = e;
                    let _ = fs::remove_file(&gz_tmp);
                }
            }
        }
        let _ = fs::remove_file(&gz_tmp);
        if !ok {
            return Err(format!("download of {gz_name} failed: {last_err}"));
        }
        on_progress(i, n, gz_name, 1.0);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Lazy load + translate
// ---------------------------------------------------------------------------

struct Cache {
    dir: PathBuf,
    core: Option<Arc<SharedCore>>,
    translators: HashMap<(String, String), Arc<Translator>>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
/// Test hook (`--selftest`): makes the local engine report unavailable so the online fallback
/// chain can be exercised on the same machine with the packs still installed.
static FORCE_FAIL: AtomicBool = AtomicBool::new(false);

/// Force the local engine to fail (used only by `--selftest` to verify the fallback path).
pub fn set_force_fail(v: bool) {
    FORCE_FAIL.store(v, Ordering::SeqCst);
}

fn cache_lock() -> std::sync::MutexGuard<'static, Option<Cache>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

fn load_translator(dir: &Path, src: &'static str, tgt: &'static str) -> Result<Arc<Translator>, String> {
    let mut guard = cache_lock();
    let cache = match guard.as_mut() {
        Some(c) if c.dir == dir => c,
        _ => {
            *guard = Some(Cache {
                dir: dir.to_path_buf(),
                core: None,
                translators: HashMap::new(),
            });
            guard.as_mut().unwrap()
        }
    };
    let key = (src.to_string(), tgt.to_string());
    if let Some(t) = cache.translators.get(&key) {
        return Ok(t.clone());
    }
    if cache.core.is_none() {
        let core = SharedCore::from_file(dir.join("core.ttpack"))
            .map_err(|e| format!("local core load: {e}"))?;
        cache.core = Some(Arc::new(core));
    }
    let core = cache.core.clone().unwrap();
    let mut tr = Translator::load_with_core(
        core,
        dir.join(format!("{src}.ttpack")),
        dir.join(format!("{src}_in.ttpack")),
        dir.join(format!("{tgt}.ttpack")),
        dir.join(format!("{tgt}_out.ttpack")),
    )
    .map_err(|e| format!("local pair load: {e}"))?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    tr.set_threads(threads);
    let tr = Arc::new(tr);
    cache.translators.insert(key, tr.clone());
    Ok(tr)
}

/// Translate `text` locally with tinytranslate (`src`/`target` are `en`/`fa`/`tr`).
/// `live` selects the fastest greedy decode for live subtitles; standard translation uses the
/// small batched beam for better quality. Returns `Err` (never panics) whenever the packs for
/// this direction are not ready or the engine cannot load, so the caller can fall back online.
pub fn translate(text: &str, src: &str, target: &str, live: bool) -> Result<String, String> {
    if FORCE_FAIL.load(Ordering::SeqCst) {
        return Err("local engine disabled for test".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("empty text".into());
    }
    let Some(src) = supported_lang(src) else {
        return Err("unsupported local source language".into());
    };
    let Some(tgt) = supported_lang(target) else {
        return Err("unsupported local target language".into());
    };
    if src == tgt {
        return Err("same source and target language".into());
    }
    let dir = models_dir();
    if !pair_ready(&dir, src, tgt) {
        return Err("local model packs not ready".into());
    }
    let tr = load_translator(&dir, src, tgt)?;
    let opt = TranslateOptions {
        is_html: false,
        beam: if live { 1 } else { 2 },
        ..Default::default()
    };
    // Serialized through the cache lock inside `load_translator` + here: inference itself is
    // fast (~50-150 ms) and this guarantees the shared scratch pools are never used concurrently
    // by the dictation worker and the live-subtitle thread.
    let _serial = cache_lock();
    let out = tr.translate_with_options(text, opt);
    let out = out.trim().to_string();
    if out.is_empty() {
        return Err("empty local translation".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Selftest: real offline translations + priority + fallback
// ---------------------------------------------------------------------------

/// Downloads/loads tinytranslate and runs real offline translations on CI:
///   - en -> fa, fa -> en, en -> tr, tr -> en (non-empty, expected script/word)
///   - greedy live-mode latency
///   - `translate::translate` picks Local as Priority #1
///   - `translate::translate_live` picks Local too
///   - with local disabled, the online chain takes over (fallback)
pub fn selftest() -> Result<String, String> {
    let mut log = String::new();
    let dir = models_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create localtr dir: {e}"))?;
    log.push_str(&format!("localtr_dir={}\n", dir.display()));
    log.push_str(&format!("localtr_commit={TINYTRANSLATE_COMMIT}\n"));

    let t_dl = Instant::now();
    {
        let mut progress = |_i: usize, _n: usize, _name: &str, _frac: f32| {};
        ensure_models(&dir, "", &mut progress)?;
    }
    let total_bytes: u64 = PACKS
        .iter()
        .map(|(_, raw)| fs::metadata(dir.join(raw)).map(|m| m.len()).unwrap_or(0))
        .sum();
    log.push_str(&format!(
        "localtr_models_ok ms={} files={} bytes={}\n",
        t_dl.elapsed().as_millis(),
        PACKS.len(),
        total_bytes
    ));

    set_force_fail(false);
    let cases: [(&str, &str, &str, &str); 4] = [
        ("en", "fa", "Hello, how are you today?", "persian"),
        ("fa", "en", "سلام، حال شما امروز چطور است؟", "hello"),
        ("en", "tr", "Hello, how are you today?", "merhaba"),
        ("tr", "en", "Merhaba, bugün nasılsın?", "hello"),
    ];
    for (src, tgt, text, expect) in cases {
        let t0 = Instant::now();
        let out = translate(text, src, tgt, false)?;
        let ms = t0.elapsed().as_millis();
        let good = if expect == "persian" {
            crate::util::has_persian(&out)
        } else {
            out.to_lowercase().contains(expect)
        };
        log.push_str(&format!("localtr_{src}_{tgt}_ms={ms} out={out:?}\n"));
        if !good {
            return Err(format!(
                "localtr {src}->{tgt} unexpected output: {out:?}"
            ));
        }
    }

    // Greedy decode (what live subtitles use) latency on a cached translator.
    let t_live = Instant::now();
    let live_out = translate("The weather is nice today.", "en", "fa", true)?;
    log.push_str(&format!(
        "localtr_live_en_fa_ms={} out={:?}\n",
        t_live.elapsed().as_millis(),
        live_out
    ));

    // Priority #1 check: translate::translate must return the Local provider with no proxy/key.
    let t_pri = Instant::now();
    let tr = crate::translate::translate("Hello, how are you today?", "en", "fa", "", "")?;
    log.push_str(&format!(
        "localtr_priority_ms={} provider={} out={:?}\n",
        t_pri.elapsed().as_millis(),
        tr.provider,
        tr.text
    ));
    if tr.provider != "Local" {
        return Err(format!(
            "translate() did not pick Local first (provider={})",
            tr.provider
        ));
    }
    if !crate::util::has_persian(&tr.text) {
        return Err("Local translation via translate() did not return Persian".into());
    }

    // Live-subtitles path must also use Local first.
    let tr_live = crate::translate::translate_live("How are you?", "en", "fa", "", "", &[])?;
    log.push_str(&format!(
        "localtr_live_path provider={} out={:?}\n",
        tr_live.provider, tr_live.text
    ));
    if tr_live.provider != "Local" {
        return Err(format!(
            "translate_live() did not pick Local first (provider={})",
            tr_live.provider
        ));
    }

    // Fallback check: with local unavailable, the online chain (or Gemini when a key is set)
    // must take over. If the CI machine has no route to the public providers, the attempt is
    // still verified (a clean Err, never a panic or a Local result).
    set_force_fail(true);
    let fb = crate::translate::translate("Hello, how are you today?", "en", "fa", "", "");
    set_force_fail(false);
    match fb {
        Ok(t) if t.provider != "Local" && !t.text.trim().is_empty() => {
            log.push_str(&format!(
                "localtr_fallback_ok provider={} out={:?}\n",
                t.provider, t.text
            ));
        }
        Ok(t) => {
            return Err(format!(
                "fallback unexpectedly reported Local or empty: provider={} text={:?}",
                t.provider, t.text
            ));
        }
        Err(e) => {
            log.push_str(&format!("localtr_fallback_attempted online_unavailable={e}\n"));
        }
    }
    Ok(log)
}
