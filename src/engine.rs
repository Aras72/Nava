//! Model download (WinHTTP + gzip), model loading, transcription worker, clipboard + auto-paste.

use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

use crate::audio::Capture;
use crate::paste;
use crate::state::{models_dir, ready_line, AppState, LangChoice, Phase};

pub enum EngineCmd {
    Start(Instant),
    Stop,
    Cancel,
    Repaste,
    CopyLast,
    Quit,
}

const HF_BASE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
const GH_BASE: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models/";

struct ModelFile {
    gz: &'static str,
    raw: &'static str,
}

const FILES: [ModelFile; 3] = [
    ModelFile { gz: "en-fa.tzf.gz", raw: "en-fa.tzf" },
    ModelFile { gz: "silero_vad.onnx.gz", raw: "silero_vad.onnx" },
    ModelFile { gz: "tinylid.bin.gz", raw: "tinylid.bin" },
];

fn lock(st: &Arc<Mutex<AppState>>) -> MutexGuard<'_, AppState> {
    st.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn spawn_worker(state: Arc<Mutex<AppState>>, rx: Receiver<EngineCmd>) {
    std::thread::spawn(move || worker_main(state, rx));
}

fn worker_main(state: Arc<Mutex<AppState>>, rx: Receiver<EngineCmd>) {
    let dir = models_dir();
    let _ = fs::create_dir_all(&dir);

    {
        let mut st = lock(&state);
        st.phase = Phase::Starting;
        st.status_line = "Checking model files…".into();
        st.bump();
    }

    let mut loaded: Option<(tinyasr::Models, Option<tinyasr::lid::Model>)> = None;
    match prepare_models(&state, &dir) {
        Ok(v) => loaded = Some(v),
        Err(e) => {
            let mut st = lock(&state);
            st.phase = Phase::Error(e.clone());
            st.status_line = format!("{e} — hold the hotkey to try again");
            st.bump();
        }
    }

    if loaded.is_some() {
        let mut st = lock(&state);
        st.model_ready = true;
        st.phase = Phase::Ready;
        st.status_line = ready_line(st.hotkey);
        st.overlay = Some("Ready ✓".into());
        st.overlay_until = Some(Instant::now() + Duration::from_millis(1600));
        st.bump();
    }

    let mut capture: Option<Capture> = None;

    loop {
        let cmd = match rx.recv() {
            Ok(c) => c,
            Err(_) => break,
        };
        match cmd {
            EngineCmd::Quit => break,
            EngineCmd::Start(at) => {
                if at.elapsed() > Duration::from_millis(700) {
                    continue; // stale (e.g. pressed while the previous take was transcribing)
                }
                // If a previous model load/download failed, retry it on demand.
                if loaded.is_none() {
                    match prepare_models(&state, &dir) {
                        Ok(v) => {
                            loaded = Some(v);
                            let mut st = lock(&state);
                            st.model_ready = true;
                            st.phase = Phase::Ready;
                            st.status_line = ready_line(st.hotkey);
                            st.bump();
                        }
                        Err(e) => {
                            let mut st = lock(&state);
                            st.phase = Phase::Error(e.clone());
                            st.status_line = format!("{e} — hold the hotkey to try again");
                            st.bump();
                            continue;
                        }
                    }
                }
                let ok_phase = {
                    let st = lock(&state);
                    st.model_ready && st.phase == Phase::Ready
                };
                if !ok_phase || capture.is_some() {
                    continue;
                }
                let mic_pref = {
                    let st = lock(&state);
                    st.mic.trim().to_string()
                };
                let pref = if mic_pref.is_empty() {
                    None
                } else {
                    Some(mic_pref.as_str())
                };
                match crate::audio::start_capture(pref) {
                    Ok(cap) => {
                        let fell_back = cap.fell_back;
                        capture = Some(cap);
                        let mut st = lock(&state);
                        st.phase = Phase::Recording;
                        st.recording_since = Some(Instant::now());
                        st.status_line = if fell_back {
                            "Listening… (System default)".into()
                        } else {
                            "Listening…".into()
                        };
                        st.overlay = None;
                        st.overlay_until = None;
                        st.bump();
                    }
                    Err(e) => {
                        let mut st = lock(&state);
                        st.phase = Phase::Ready;
                        st.status_line = format!("Microphone error: {e}");
                        st.overlay = Some("⚠ Microphone unavailable".into());
                        st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
                        st.bump();
                    }
                }
            }
            EngineCmd::Cancel => {
                capture = None; // drops the stream
                let mut st = lock(&state);
                if st.phase == Phase::Recording {
                    st.phase = Phase::Ready;
                    st.recording_since = None;
                    st.status_line = ready_line(st.hotkey);
                    st.bump();
                }
                st.overlay = None;
                st.overlay_until = None;
            }
            EngineCmd::Stop => {
                let Some(cap) = capture.take() else {
                    continue;
                };
                let (samples, rate) = cap.finish();
                let ms = samples.len() as u64 * 1000 / (rate.max(1) as u64);
                if samples.is_empty() || ms < 300 {
                    let mut st = lock(&state);
                    st.phase = Phase::Ready;
                    st.recording_since = None;
                    st.status_line = "Recording too short — try again".into();
                    st.overlay = None;
                    st.overlay_until = None;
                    st.bump();
                    continue;
                }
                {
                    let mut st = lock(&state);
                    st.phase = Phase::Transcribing;
                    st.status_line = "Transcribing…".into();
                    st.overlay = Some("Transcribing…".into());
                    st.overlay_until = None;
                    st.bump();
                }

                // 16 kHz mono (windowed-sinc resampler from tinyasr itself), with a little silence padding.
                let mut pcm = tinyasr::lid::resample(&samples, rate, 16000);
                if pcm.is_empty() {
                    pcm = samples;
                }
                let mut padded = Vec::with_capacity(pcm.len() + 6400);
                padded.extend(std::iter::repeat(0.0f32).take(1600));
                padded.extend_from_slice(&pcm);
                padded.extend(std::iter::repeat(0.0f32).take(4800));

                let (choice, auto_paste) = {
                    let st = lock(&state);
                    (st.lang, st.auto_paste)
                };

                let Some((models, lid)) = loaded.as_mut() else {
                    continue;
                };
                match transcribe(models, lid.as_ref(), &padded, choice) {
                    Ok((text, detected)) => {
                        if text.is_empty() {
                            let mut st = lock(&state);
                            st.phase = Phase::Ready;
                            st.recording_since = None;
                            let hk = crate::state::hotkey_name(st.hotkey);
                            st.status_line = format!("No speech detected — hold {hk} and speak");
                            st.overlay = None;
                            st.overlay_until = None;
                            st.bump();
                            continue;
                        }
                        // Save to the 5-day rolling history (prunes expired entries atomically).
                        let lang_tag = match detected.as_deref() {
                            Some("fa") => "fa",
                            Some("en") => "en",
                            _ => match choice {
                                LangChoice::En => "en",
                                _ => "fa",
                            },
                        };
                        crate::history::append(&text, lang_tag);
                        // 1) Always put the UTF-8 text on the Windows clipboard FIRST.
                        let copied = paste::set_clipboard_text(&text);
                        // 2) Wait ~100 ms so RDP (mstsc.exe) clipboard redirection can sync to the remote
                        //    session before paste arrives, then send Ctrl+V if auto-paste is on.
                        let mut pasted = false;
                        if copied && auto_paste {
                            std::thread::sleep(Duration::from_millis(100));
                            pasted = paste::send_paste();
                        }
                        let lang_note = match detected.as_deref() {
                            Some("fa") => " — language: Persian",
                            Some("en") => " — language: English",
                            _ => "",
                        };
                        let mut st = lock(&state);
                        st.last_text = text;
                        st.phase = Phase::Ready;
                        st.recording_since = None;
                        let (line, overlay) = if pasted {
                            (format!("Pasted ✓{lang_note}"), "Pasted ✓".to_string())
                        } else if copied {
                            (
                                format!("Copied to clipboard{lang_note} — press Ctrl+Shift+V to paste"),
                                "Copied ✓".to_string(),
                            )
                        } else {
                            (
                                "Clipboard copy failed".to_string(),
                                "⚠ Copy failed".to_string(),
                            )
                        };
                        st.status_line = line;
                        st.overlay = Some(overlay);
                        st.overlay_until = Some(Instant::now() + Duration::from_millis(1500));
                        st.bump();
                    }
                    Err(e) => {
                        let mut st = lock(&state);
                        st.phase = Phase::Ready;
                        st.recording_since = None;
                        st.status_line = format!("Transcription failed: {e}");
                        st.overlay = Some("⚠ Transcription failed".into());
                        st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
                        st.bump();
                    }
                }
            }
            EngineCmd::Repaste => {
                let text = {
                    let st = lock(&state);
                    st.last_text.clone()
                };
                if text.is_empty() {
                    continue;
                }
                let copied = paste::set_clipboard_text(&text);
                let mut sent = false;
                if copied {
                    std::thread::sleep(Duration::from_millis(100));
                    sent = paste::send_paste();
                }
                let mut st = lock(&state);
                st.status_line = if sent {
                    "Pasted again ✓".into()
                } else if copied {
                    "Text is on the clipboard — press Paste manually".into()
                } else {
                    "Clipboard copy failed".into()
                };
                st.overlay = Some(
                    if sent {
                        "Pasted ✓"
                    } else {
                        "⚠ Paste failed"
                    }
                    .into(),
                );
                st.overlay_until = Some(Instant::now() + Duration::from_millis(1200));
                st.bump();
            }
            EngineCmd::CopyLast => {
                let text = {
                    let st = lock(&state);
                    st.last_text.clone()
                };
                if text.is_empty() {
                    continue;
                }
                let copied = paste::set_clipboard_text(&text);
                let mut st = lock(&state);
                st.status_line = if copied {
                    "Copied to clipboard ✓".into()
                } else {
                    "Clipboard copy failed".into()
                };
                st.overlay = Some(
                    if copied {
                        "Copied ✓"
                    } else {
                        "⚠ Copy failed"
                    }
                    .into(),
                );
                st.overlay_until = Some(Instant::now() + Duration::from_millis(1100));
                st.bump();
            }
        }
    }
}

/// Download (if missing) and load the models. Returns (models, tinylid).
fn prepare_models(
    state: &Arc<Mutex<AppState>>,
    dir: &Path,
) -> Result<(tinyasr::Models, Option<tinyasr::lid::Model>), String> {
    ensure_models(state, dir)?;
    load_models(state, dir)
}

fn ensure_models(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<(), String> {
    let _ = fs::create_dir_all(dir);
    for (i, f) in FILES.iter().enumerate() {
        let dest = dir.join(f.raw);
        if dest.exists() && fs::metadata(&dest).map(|m| m.len() > 1024).unwrap_or(false) {
            continue;
        }
        let mut last_err = String::new();
        let mut ok = false;
        for base in [HF_BASE, GH_BASE] {
            let url = format!("{base}{}", f.gz);
            match download_and_gunzip(state, &url, &dest, f.gz, i) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) => {
                    last_err = e;
                }
            }
        }
        if !ok {
            return Err(format!("Download of {} failed: {last_err}", f.gz));
        }
    }
    Ok(())
}

fn download_and_gunzip(
    state: &Arc<Mutex<AppState>>,
    url: &str,
    dest: &Path,
    name: &str,
    idx: usize,
) -> Result<(), String> {
    {
        let mut st = lock(state);
        st.phase = Phase::Downloading;
        st.dl_file = format!("{name} ({}/3)", idx + 1);
        st.dl_frac = 0.0;
        st.dl_detail = String::new();
        st.status_line = format!("Downloading models… ({}/3)", idx + 1);
        st.bump();
    }
    let (reader, total) = http_open(url)?;
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let file = fs::File::create(&part).map_err(|e| format!("cannot create {}: {e}", part.display()))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut decoder = GzDecoder::new(ProgressReader {
        inner: reader,
        state: state.clone(),
        total,
        name: name.to_string(),
        idx,
        read: 0,
        last: Instant::now() - Duration::from_secs(1),
    });
    if let Err(e) = std::io::copy(&mut decoder, &mut writer) {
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
    if let Err(e) = fs::rename(&part, dest) {
        let _ = fs::remove_file(&part);
        return Err(format!("rename error: {e}"));
    }
    drop(decoder);
    Ok(())
}

struct HttpReader {
    session: *mut c_void,
    connect: *mut c_void,
    request: *mut c_void,
}

impl Read for HttpReader {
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

impl Drop for HttpReader {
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

struct ProgressReader {
    inner: HttpReader,
    state: Arc<Mutex<AppState>>,
    total: u64,
    name: String,
    idx: usize,
    read: u64,
    last: Instant,
}

impl Read for ProgressReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        if self.last.elapsed() >= Duration::from_millis(120) || n == 0 {
            self.last = Instant::now();
            let mut st = lock(&self.state);
            st.phase = Phase::Downloading;
            st.dl_file = format!("{} ({}/3)", self.name, self.idx + 1);
            st.dl_frac = if self.total > 0 {
                (self.read as f32 / self.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            st.dl_detail = if self.total > 0 {
                format!(
                    "{:.1} / {:.1} MB",
                    self.read as f64 / 1_048_576.0,
                    self.total as f64 / 1_048_576.0
                )
            } else {
                format!("{:.1} MB", self.read as f64 / 1_048_576.0)
            };
            st.bump();
        }
        Ok(n)
    }
}

fn parse_url(url: &str) -> Result<(&str, &str, bool), String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| "bad url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Ok((host, path, scheme.eq_ignore_ascii_case("https")))
}

fn http_open(url: &str) -> Result<(HttpReader, u64), String> {
    let (host, path, tls) = parse_url(url)?;
    let agent = crate::util::wide("Nava/1.0");
    let whost = crate::util::wide(host);
    let wpath = crate::util::wide(path);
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
        let _ = WinHttpSetTimeouts(session, 15000, 15000, 30000, 30000);
        let port = if tls {
            INTERNET_DEFAULT_HTTPS_PORT
        } else {
            80u16
        };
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
        if let Err(e) = WinHttpSendRequest(request, None, None, 0, 0, 0) {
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
            HttpReader {
                session,
                connect,
                request,
            },
            total,
        ))
    }
}

fn load_models(
    state: &Arc<Mutex<AppState>>,
    dir: &Path,
) -> Result<(tinyasr::Models, Option<tinyasr::lid::Model>), String> {
    {
        let mut st = lock(state);
        st.phase = Phase::Loading;
        st.status_line = "Loading models into memory… (a few seconds)".into();
        st.dl_frac = 1.0;
        st.bump();
    }
    let asr = dir.join("en-fa.tzf");
    let vad = dir.join("silero_vad.onnx");
    let lid_path = dir.join("tinylid.bin");

    let mut models = tinyasr::Models::load_file(&asr, &vad).map_err(|e| format!("Model load error: {e}"))?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    models.set_threads(threads);

    let langs = models.langs();
    let has_fa = langs.iter().any(|l| l.eq_ignore_ascii_case("fa"));
    let has_en = langs.iter().any(|l| l.eq_ignore_ascii_case("en"));
    if !has_fa || !has_en {
        return Err(format!("en-fa model does not contain fa/en languages: {langs:?}"));
    }

    let mut lid: Option<tinyasr::lid::Model> = None;
    if let Ok(bytes) = fs::read(&lid_path) {
        if let Ok(mut m) = tinyasr::lid::Model::from_bytes(&bytes) {
            if let Ok(vb) = fs::read(&vad) {
                let _ = m.set_vad(&vb);
            }
            m.set_threads(threads);
            lid = Some(m);
        }
    }
    Ok((models, lid))
}

fn transcribe(
    models: &tinyasr::Models,
    lid: Option<&tinyasr::lid::Model>,
    pcm: &[f32],
    choice: LangChoice,
) -> Result<(String, Option<String>), String> {
    let mut detected: Option<String> = None;
    let lang: String = match choice {
        LangChoice::Fa => "fa".to_string(),
        LangChoice::En => "en".to_string(),
        LangChoice::Auto => {
            let cands: Vec<&str> = models
                .langs()
                .into_iter()
                .filter(|l| l.eq_ignore_ascii_case("en") || l.eq_ignore_ascii_case("fa"))
                .collect();
            let pick = lid.and_then(|m| m.detect(pcm, &cands)).map(|(l, _p)| l);
            let l = pick.unwrap_or_else(|| "fa".to_string());
            detected = Some(l.clone());
            l
        }
    };
    let mut tr = tinyasr::Transcription::new(models, &lang, tinyasr::DEFAULT_BEAM).map_err(|e| e.to_string())?;
    tr.push(pcm);
    tr.finish();
    let mut out = String::new();
    for words in tr.by_ref() {
        let mut piece = String::new();
        for w in &words {
            if !piece.is_empty() && !w.join {
                piece.push(' ');
            }
            piece.push_str(&w.text);
        }
        let piece = piece.trim();
        if !piece.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(piece);
        }
    }
    Ok((out.trim().to_string(), detected))
}

/// Headless verification used by CI: download/load models, run tinyasr end-to-end on 1.5 s of audio.
pub fn selftest() -> Result<String, String> {
    let state = Arc::new(Mutex::new(AppState::new()));
    let dir = models_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create models dir: {e}"))?;
    let mut log = String::new();
    log.push_str(&format!("models_dir={}\n", dir.display()));

    ensure_models(&state, &dir)?;
    log.push_str("download_ok\n");

    let (models, lid) = load_models(&state, &dir)?;
    log.push_str(&format!("load_ok langs={:?}\n", models.langs()));
    log.push_str(&format!("tinylid={}\n", lid.is_some()));
    if lid.is_none() {
        return Err("tinylid model failed to load (auto language mode unavailable)".into());
    }

    // 1.5 s of low-level noise (so VAD/resampler/model paths execute without being pure digital zero)
    let n = 16000 * 3 / 2;
    let pcm: Vec<f32> = (0..n)
        .map(|i| ((i as f32) * 0.03).sin() * 0.0005)
        .collect();

    let t0 = Instant::now();
    let (text, _) = transcribe(&models, lid.as_ref(), &pcm, LangChoice::Fa)?;
    log.push_str(&format!(
        "transcribe_ok ms={} text_len={}\n",
        t0.elapsed().as_millis(),
        text.chars().count()
    ));

    if let Some(m) = lid.as_ref() {
        let det = m.detect(&pcm, &["en", "fa"]);
        match &det {
            Some((l, p)) => log.push_str(&format!("lid_silence lang={} p={:.3}\n", l, p)),
            None => log.push_str("lid_silence lang=none\n"),
        }
    }

    // Real speech check: a public-domain 11 s English clip (whisper.cpp samples/jfk.wav, 16 kHz mono s16).
    let wav = read_wav_mono16(include_bytes!("../assets/selftest_jfk.wav"))
        .ok_or_else(|| "embedded selftest wav could not be parsed".to_string())?;
    log.push_str(&format!("wav_samples={} ({:.1}s)\n", wav.len(), wav.len() as f32 / 16000.0));
    if let Some(m) = lid.as_ref() {
        match m.detect(&wav, &["en", "fa"]) {
            Some((l, p)) => {
                log.push_str(&format!("lid_speech lang={} p={:.3}\n", l, p));
                if l != "en" {
                    return Err(format!("tinylid detected '{l}' instead of 'en' for English speech"));
                }
            }
            None => return Err("tinylid returned no language for English speech".into()),
        }
    }
    let t1 = Instant::now();
    let (text, _) = transcribe(&models, lid.as_ref(), &wav, LangChoice::En)?;
    log.push_str(&format!(
        "transcribe_en ms={} text={:?}\n",
        t1.elapsed().as_millis(),
        text
    ));
    let low = text.to_lowercase();
    if !low.contains("country") || !low.contains("american") {
        return Err(format!("unexpected English transcription: {text:?}"));
    }
    let (fa_text, _) = transcribe(&models, lid.as_ref(), &wav, LangChoice::Fa)?;
    log.push_str(&format!("transcribe_fa_on_en_audio text={:?}\n", fa_text));
    log.push_str("selftest_ok\n");
    Ok(log)
}

fn read_wav_mono16(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let sz = u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        if id == b"data" {
            let end = (i + 8 + sz).min(bytes.len());
            let d = &bytes[i + 8..end];
            return Some(
                d.chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect(),
            );
        }
        i = i.checked_add(8 + sz + (sz & 1))?;
    }
    None
}
