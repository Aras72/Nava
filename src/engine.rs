//! Model download (WinHTTP + gzip), model loading, transcription worker, clipboard + auto-paste.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

use crate::audio::Capture;
use crate::loopback::{self, LiveEvent};
use crate::paste;
use crate::state::{
    models_dir, ready_line, translate_hotkey_name, AppState, LangChoice, LiveSubState, Phase,
    TranslateHotkeyChoice, TranslateTo,
};

pub enum EngineCmd {
    Start(Instant),
    Stop,
    StartTranslate(Instant),
    StopTranslate,
    /// Make sure the optional Turkish model is downloaded and loaded (lazy, background).
    EnsureTurkish,
    /// Turn Live System-Audio Subtitles on (start WASAPI loopback) or off (stop it).
    LiveToggle,
    /// Stop Live System-Audio Subtitles now (the dock's × button).
    LiveStop,
    Cancel,
    Repaste,
    CopyLast,
    Quit,
}

const HF_BASE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
const GH_BASE: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models/";
/// Backup copy of the same model files archived in this repository's `models-backup-2026-12`
/// release; used last so downloads still work even if both upstream sources disappear.
const BACKUP_BASE: &str =
    "https://github.com/Aras72/Nava/releases/download/models-backup-2026-12/";

struct ModelFile {
    gz: &'static str,
    raw: &'static str,
}

/// Core models required for offline dictation (English + Persian + VAD + language ID).
const FILES: [ModelFile; 3] = [
    ModelFile { gz: "en-fa.tzf.gz", raw: "en-fa.tzf" },
    ModelFile { gz: "silero_vad.onnx.gz", raw: "silero_vad.onnx" },
    ModelFile { gz: "tinylid.bin.gz", raw: "tinylid.bin" },
];

/// Optional Turkish (Turkish + Azerbaijani) model, downloaded lazily when Turkish is selected.
const TR_FILE_GZ: &str = "tr-az.tzf.gz";
const TR_FILE_RAW: &str = "tr-az.tzf";

struct Loaded {
    en_fa: tinyasr::Models,
    tr: Option<tinyasr::Models>,
    lid: Option<tinyasr::lid::Model>,
}

/// One in-progress recording, and whether it was started by the translate hotkey.
struct Take {
    cap: Capture,
    translate: bool,
}

fn lock(st: &Arc<Mutex<AppState>>) -> MutexGuard<'_, AppState> {
    st.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shared, read-mostly model set: mic dictation (worker thread) and live subtitles (live
/// thread) both transcribe concurrently through read locks; tinyasr's Models is read-only
/// and designed to serve several sessions at once (its parallel pool serializes steps).
type SharedLoaded = Arc<RwLock<Option<Loaded>>>;

fn rd(l: &SharedLoaded) -> RwLockReadGuard<'_, Option<Loaded>> {
    l.read().unwrap_or_else(|e| e.into_inner())
}

fn wr(l: &SharedLoaded) -> RwLockWriteGuard<'_, Option<Loaded>> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

/// Resets the "mic dictation active" flag when a take finishes (including early returns).
struct MicFlag(Arc<AtomicBool>);
impl Drop for MicFlag {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// One running Live System-Audio Subtitles session: WASAPI loopback → live ASR thread →
/// bounded FIFO translation queue → live translate thread → dock.
struct LiveSession {
    capture: Option<loopback::LiveCapture>,
    tx: Sender<LiveEvent>,
    cancel: Arc<AtomicBool>,
    pipeline: Arc<LivePipeline>,
    last_start: Instant,
    _threads: Vec<std::thread::JoinHandle<()>>,
}

pub fn spawn_worker(state: Arc<Mutex<AppState>>, rx: Receiver<EngineCmd>, tx: Sender<EngineCmd>) {
    std::thread::spawn(move || worker_main(state, rx, tx));
}

fn worker_main(state: Arc<Mutex<AppState>>, rx: Receiver<EngineCmd>, tx: Sender<EngineCmd>) {
    let dir = models_dir();
    let _ = fs::create_dir_all(&dir);

    {
        let mut st = lock(&state);
        st.phase = Phase::Starting;
        st.status_line = "Checking model files…".into();
        st.bump();
    }

    let loaded: SharedLoaded = Arc::new(RwLock::new(None));
    match prepare_models(&state, &dir) {
        Ok(v) => *wr(&loaded) = Some(v),
        Err(e) => {
            let mut st = lock(&state);
            st.phase = Phase::Error(e.clone());
            st.status_line = format!("{e} — hold the hotkey to try again");
            st.bump();
        }
    }

    let mut queue_turkish = false;
    let mut did_load = false;
    {
        let mut guard = wr(&loaded);
        if let Some(l) = guard.as_mut() {
            did_load = true;
            // Saved language needs Turkish: load it right away when it is already on disk,
            // otherwise queue the lazy download (startup never blocks when offline).
            let want_tr = {
                let st = lock(&state);
                matches!(st.lang, LangChoice::Tr | LangChoice::Auto3)
            };
            if want_tr {
                if tr_file_ready(&dir) {
                    if let Ok(m) = load_tr_models(&state, &dir) {
                        l.tr = Some(m);
                    }
                } else {
                    queue_turkish = true;
                }
            }
        }
    }
    if did_load {
        let mut st = lock(&state);
        st.model_ready = true;
        st.phase = Phase::Ready;
        st.status_line = ready_line(st.hotkey);
        st.overlay = Some("Ready ✓".into());
        st.overlay_until = Some(Instant::now() + Duration::from_millis(1600));
        st.bump();
    }
    if queue_turkish {
        let _ = tx.send(EngineCmd::EnsureTurkish);
    }

    let mut capture: Option<Take> = None;
    let mic_active = Arc::new(AtomicBool::new(false));
    let live_gen = Arc::new(AtomicU64::new(0));
    let mut live: Option<LiveSession> = None;

    loop {
        // While live subtitles are on, wake up periodically to retry a missing/stopped
        // loopback stream; otherwise block for the next command exactly as before.
        let cmd = if live.is_some() {
            match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };
        let Some(cmd) = cmd else {
            live_tick(&state, &mut live);
            continue;
        };
        match cmd {
            EngineCmd::Quit => {
                stop_live(&state, &mut live, &live_gen, false);
                break;
            }
            EngineCmd::LiveToggle => {
                if live.is_some() {
                    stop_live(&state, &mut live, &live_gen, true);
                } else {
                    start_live(&state, &loaded, &mut live, &mic_active, &live_gen);
                }
            }
            EngineCmd::LiveStop => stop_live(&state, &mut live, &live_gen, true),
            EngineCmd::EnsureTurkish => {
                let need = {
                    let l = rd(&loaded);
                    match l.as_ref() {
                        None => continue,
                        Some(x) => x.tr.is_none(),
                    }
                };
                if !need {
                    continue;
                }
                match prepare_tr(&state, &dir) {
                    Ok(m) => {
                        if let Some(l) = wr(&loaded).as_mut() {
                            l.tr = Some(m);
                        }
                        let mut st = lock(&state);
                        if matches!(st.phase, Phase::Downloading | Phase::Loading) {
                            st.phase = Phase::Ready;
                        }
                        if matches!(st.lang, LangChoice::Tr | LangChoice::Auto3) {
                            st.status_line = "Turkish model ready ✓".into();
                        }
                        st.bump();
                    }
                    Err(_) => {
                        let mut st = lock(&state);
                        if matches!(st.phase, Phase::Downloading | Phase::Loading) {
                            st.phase = Phase::Ready;
                        }
                        if matches!(st.lang, LangChoice::Tr | LangChoice::Auto3) {
                            st.status_line =
                                "Turkish model unavailable — check your connection".into();
                        }
                        st.bump();
                    }
                }
            }
            EngineCmd::Start(at) => {
                handle_start(
                    &state,
                    &dir,
                    &loaded,
                    &mut capture,
                    &mic_active,
                    at,
                    false,
                );
            }
            EngineCmd::StartTranslate(at) => {
                handle_start(
                    &state,
                    &dir,
                    &loaded,
                    &mut capture,
                    &mic_active,
                    at,
                    true,
                );
            }
            EngineCmd::Cancel => {
                capture = None; // drops the stream
                mic_active.store(false, Ordering::SeqCst);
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
            EngineCmd::Stop | EngineCmd::StopTranslate => {
                // Keep loopback chunks paused until this take is transcribed and pasted.
                let _mic = MicFlag(mic_active.clone());
                handle_stop(&state, &loaded, capture.take());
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
    stop_live(&state, &mut live, &live_gen, false);
}

fn handle_start(
    state: &Arc<Mutex<AppState>>,
    dir: &Path,
    loaded: &SharedLoaded,
    capture: &mut Option<Take>,
    mic_active: &Arc<AtomicBool>,
    at: Instant,
    translate: bool,
) {
    if at.elapsed() > Duration::from_millis(700) {
        return; // stale (e.g. pressed while the previous take was transcribing)
    }
    // If a previous model load/download failed, retry it on demand.
    if rd(loaded).is_none() {
        match prepare_models(state, dir) {
            Ok(v) => {
                *wr(loaded) = Some(v);
                let mut st = lock(state);
                st.model_ready = true;
                st.phase = Phase::Ready;
                st.status_line = ready_line(st.hotkey);
                st.bump();
            }
            Err(e) => {
                let mut st = lock(state);
                st.phase = Phase::Error(e.clone());
                st.status_line = format!("{e} — hold the hotkey to try again");
                st.bump();
                return;
            }
        }
    }
    // Turkish is selected explicitly: make sure the Turkish model is present before recording.
    let choice = {
        let st = lock(state);
        st.lang
    };
    if choice == LangChoice::Tr && rd(loaded).as_ref().map_or(true, |l| l.tr.is_none()) {
        match prepare_tr(state, dir) {
            Ok(m) => {
                if let Some(l) = wr(loaded).as_mut() {
                    l.tr = Some(m);
                }
                let mut st = lock(state);
                st.phase = Phase::Ready;
                st.bump();
            }
            Err(_) => {
                let mut st = lock(state);
                st.phase = Phase::Ready;
                st.status_line = "Turkish model unavailable — check your connection".into();
                st.overlay = Some("⚠ Turkish model unavailable".into());
                st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
                st.bump();
                return;
            }
        }
    }
    let ok_phase = {
        let st = lock(state);
        st.model_ready && st.phase == Phase::Ready
    };
    if !ok_phase || capture.is_some() {
        return;
    }
    let mic_pref = {
        let st = lock(state);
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
            *capture = Some(Take { cap, translate });
            mic_active.store(true, Ordering::SeqCst);
            let mut st = lock(state);
            st.phase = Phase::Recording;
            st.recording_since = Some(Instant::now());
            let target = st.translate_to;
            if translate {
                let pill = format!("Listening (→ {})…", target.upper());
                st.status_line = if fell_back {
                    format!("Listening (→ {})… (System default)", target.upper())
                } else {
                    pill.clone()
                };
                st.overlay = Some(pill);
            } else {
                st.status_line = if fell_back {
                    "Listening… (System default)".into()
                } else {
                    "Listening…".into()
                };
                st.overlay = None;
            }
            st.overlay_until = None;
            st.bump();
        }
        Err(e) => {
            let mut st = lock(state);
            st.phase = Phase::Ready;
            st.status_line = format!("Microphone error: {e}");
            st.overlay = Some("⚠ Microphone unavailable".into());
            st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
            st.bump();
        }
    }
}

fn handle_stop(state: &Arc<Mutex<AppState>>, loaded: &SharedLoaded, take: Option<Take>) {
    let Some(take) = take else {
        return;
    };
    let translate = take.translate;
    let (samples, rate) = take.cap.finish();
    let ms = samples.len() as u64 * 1000 / (rate.max(1) as u64);
    if samples.is_empty() || ms < 300 {
        let mut st = lock(state);
        st.phase = Phase::Ready;
        st.recording_since = None;
        st.status_line = "Recording too short — try again".into();
        st.overlay = None;
        st.overlay_until = None;
        st.bump();
        return;
    }
    {
        let mut st = lock(state);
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

    let (choice, auto_paste, target, proxy, gemini_key) = {
        let st = lock(state);
        (
            st.lang,
            st.auto_paste,
            st.translate_to,
            st.proxy.clone(),
            st.gemini_key.clone(),
        )
    };

    let transcribed = {
        let guard = rd(loaded);
        match guard.as_ref() {
            Some(loaded_ref) => transcribe(loaded_ref, &padded, choice),
            None => return,
        }
    };
    match transcribed {
        Ok((text, src)) => {
            if text.is_empty() {
                let mut st = lock(state);
                st.phase = Phase::Ready;
                st.recording_since = None;
                st.status_line = if translate {
                    match st.translate_hotkey {
                        TranslateHotkeyChoice::Off => "No speech detected — try again".to_string(),
                        t => format!(
                            "No speech detected — hold {} and speak",
                            translate_hotkey_name(t)
                        ),
                    }
                } else {
                    let hk = crate::state::hotkey_name(st.hotkey);
                    format!("No speech detected — hold {hk} and speak")
                };
                st.overlay = None;
                st.overlay_until = None;
                st.bump();
                return;
            }
            if translate && src != target.code() {
                translate_and_paste(state, &text, &src, target, auto_paste, &proxy, &gemini_key);
            } else {
                // Normal offline dictation (also used when the source already equals the target).
                finish_dictation(state, &text, &src, auto_paste);
            }
        }
        Err(e) => {
            let mut st = lock(state);
            st.phase = Phase::Ready;
            st.recording_since = None;
            st.status_line = format!("Transcription failed: {e}");
            st.overlay = Some("⚠ Transcription failed".into());
            st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
            st.bump();
        }
    }
}

// ---------------------------------------------------------------------------
// Live System-Audio Subtitles (WASAPI loopback → transcribe → translate → dock)
// ---------------------------------------------------------------------------

/// True while the background tinytranslate pack download thread is running.
static LOCAL_DL_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
/// Unix seconds of the last background download attempt (throttles retries after a failure).
static LOCAL_DL_LAST_TRY: AtomicU64 = AtomicU64::new(0);

/// Lazily download the tinytranslate offline-translation packs in the background the first time
/// translation (hotkey or live subtitles) is triggered. Never blocks UI or dictation; failures
/// leave the online chain working and are retried at most once per minute.
pub(crate) fn trigger_local_translator_download(state: &Arc<Mutex<AppState>>) {
    let dir = crate::localtr::models_dir();
    if crate::localtr::all_ready(&dir) {
        return;
    }
    if LOCAL_DL_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = LOCAL_DL_LAST_TRY.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 60 {
        LOCAL_DL_IN_FLIGHT.store(false, Ordering::SeqCst);
        return;
    }
    LOCAL_DL_LAST_TRY.store(now, Ordering::Relaxed);
    let state = state.clone();
    std::thread::spawn(move || {
        let proxy = {
            let st = lock(&state);
            st.proxy.clone()
        };
        let res = {
            let mut on_progress = |i: usize, n: usize, name: &str, _frac: f32| {
                let mut st = lock(&state);
                if st.phase == Phase::Ready {
                    let short = name.trim_end_matches(".ttpack.gz");
                    st.status_line = format!(
                        "Downloading offline translator… ({}/{n}) {short}",
                        i + 1
                    );
                    st.bump();
                }
            };
            crate::localtr::ensure_models(&dir, &proxy, &mut on_progress)
        };
        if res.is_ok() {
            let mut st = lock(&state);
            if st.phase == Phase::Ready {
                st.status_line = "Offline translator ready ✓".into();
                st.bump();
            }
        }
        LOCAL_DL_IN_FLIGHT.store(false, Ordering::SeqCst);
    });
}

/// Turn live subtitles on: start the WASAPI loopback capture and the live worker thread.
/// Nothing is captured until the user explicitly clicks the toggle.
fn start_live(
    state: &Arc<Mutex<AppState>>,
    loaded: &SharedLoaded,
    live: &mut Option<LiveSession>,
    mic_active: &Arc<AtomicBool>,
    live_gen: &Arc<AtomicU64>,
) {
    // Models must be in memory; retry a failed load once when subtitles are turned on.
    if rd(loaded).is_none() {
        match prepare_models(state, &models_dir()) {
            Ok(v) => {
                *wr(loaded) = Some(v);
                let mut st = lock(state);
                st.model_ready = true;
                if !matches!(st.phase, Phase::Ready | Phase::Recording) {
                    st.phase = Phase::Ready;
                    st.status_line = ready_line(st.hotkey);
                }
                st.bump();
            }
            Err(e) => {
                let mut st = lock(state);
                st.status_line = format!("Live subtitles unavailable — {e}");
                st.bump();
                return;
            }
        }
    }
    let gen = live_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = std::sync::mpsc::channel::<LiveEvent>();
    let cancel = Arc::new(AtomicBool::new(false));
    let pipeline = Arc::new(LivePipeline::new());
    // Live ASR thread: loopback chunks → offline transcription → bounded FIFO queue. It never
    // blocks on HTTP translation, so the next chunk no longer overwrites an older sentence
    // while the previous one is still being translated.
    let asr_thread = {
        let state = state.clone();
        let loaded = loaded.clone();
        let cancel = cancel.clone();
        let live_gen = live_gen.clone();
        let mic_active = mic_active.clone();
        let pipeline = pipeline.clone();
        std::thread::spawn(move || {
            live_thread(state, loaded, rx, cancel, gen, live_gen, mic_active, pipeline)
        })
    };
    // Live translate thread: pops queued sentences in FIFO order, translates them and updates
    // the dock strictly in order (a slow network never makes the next sentence skip ahead).
    let translate_thread = {
        let state = state.clone();
        let cancel = cancel.clone();
        let live_gen = live_gen.clone();
        let pipeline = pipeline.clone();
        std::thread::spawn(move || live_translate_thread(state, pipeline, cancel, gen, live_gen))
    };
    let mut session = LiveSession {
        capture: None,
        tx: tx.clone(),
        cancel,
        pipeline,
        last_start: Instant::now(),
        _threads: vec![asr_thread, translate_thread],
    };
    let opened = loopback::start(tx);
    let mut st = lock(state);
    st.live_on = true;
    st.live_sub_text.clear();
    st.live_sub_rtl = false;
    st.live_sub_offline = false;
    match opened {
        Ok(cap) => {
            session.capture = Some(cap);
            st.live_sub_state = LiveSubState::Listening;
            if st.phase == Phase::Ready {
                st.status_line = "Live subtitles on — listening to system audio".into();
            }
        }
        Err(_) => {
            st.live_sub_state = LiveSubState::NoAudioDevice;
            if st.phase == Phase::Ready {
                st.status_line = "Live subtitles on — no system audio device".into();
            }
        }
    }
    st.bump();
    drop(st);
    *live = Some(session);
    // Warm the offline translator packs in the background so live subtitles can switch to
    // Priority #1 (Local, zero network) as soon as they are on disk.
    trigger_local_translator_download(state);
}

/// Turn live subtitles off: the loopback stream is dropped immediately (zero capture while off).
fn stop_live(
    state: &Arc<Mutex<AppState>>,
    live: &mut Option<LiveSession>,
    live_gen: &Arc<AtomicU64>,
    announce: bool,
) {
    live_gen.fetch_add(1, Ordering::SeqCst);
    if let Some(mut s) = live.take() {
        s.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = s.capture.take() {
            c.stop(); // drops the WASAPI stream and joins the chunker thread right here
        }
        // Drain the translation queue and wake the translate thread right away so nothing
        // stale can flash on the dock; the live_gen bump discards any in-flight translation.
        s.pipeline.close();
        // Both live threads exit on their own (cancel flag / closed channel / live_gen).
    }
    let mut st = lock(state);
    st.live_on = false;
    st.live_sub_text.clear();
    st.live_sub_rtl = false;
    st.live_sub_offline = false;
    st.live_sub_state = LiveSubState::Listening;
    if announce && st.phase == Phase::Ready {
        st.status_line = "Live subtitles off".into();
    }
    st.bump();
}

/// Periodic retry of the loopback stream when no output device was available at start or
/// the device changed mid-playback (e.g. headset plugged in / Bluetooth switched).
fn live_tick(state: &Arc<Mutex<AppState>>, live: &mut Option<LiveSession>) {
    let Some(s) = live.as_mut() else {
        return;
    };
    let stopped = { lock(state).live_sub_state == LiveSubState::StreamStopped };
    if stopped && s.capture.is_some() {
        if let Some(c) = s.capture.take() {
            c.stop();
        }
        s.last_start = Instant::now() - Duration::from_secs(10);
    }
    if s.capture.is_none() && s.last_start.elapsed() >= Duration::from_millis(2500) {
        s.last_start = Instant::now();
        if let Ok(cap) = loopback::start(s.tx.clone()) {
            s.capture = Some(cap);
            let mut st = lock(state);
            if st.live_on {
                st.live_sub_state = LiveSubState::Listening;
                if st.phase == Phase::Ready {
                    st.status_line = "Live subtitles on — listening to system audio".into();
                }
                st.bump();
            }
        }
    }
}

/// Most loopback chunks kept waiting for the ASR thread: the newest 3 win when it falls behind.
const LIVE_MAX_CHUNKS: usize = 3;
/// Most sentences allowed to wait for translation (one more may be in flight over HTTP).
const LIVE_MAX_PENDING: usize = 3;

/// One transcribed sentence waiting for translation, in arrival order.
struct LiveSentence {
    seq: u64,
    src: String,
    text: String,
}

/// How many previous source lines are kept as Gemini context.
const LIVE_CONTEXT_LINES: usize = 2;

/// Bounded FIFO hand-off between the live ASR thread and the live translate thread.
#[derive(Default)]
struct LiveQueue {
    pending: VecDeque<LiveSentence>,
    /// Highest sentence sequence number already shown on the dock.
    displayed: u64,
    /// Last 1–2 source lines already handled, for context-aware Gemini translation.
    recent: VecDeque<String>,
    closed: bool,
}

impl LiveQueue {
    /// Queue one sentence. Normal dialogue is never dropped while HTTP is in flight; only
    /// when the queue genuinely overflows (more than 3 pending during a long network stall)
    /// is the oldest pending sentence dropped so subtitles recover instead of lagging far
    /// behind.
    fn push(&mut self, seq: u64, src: String, text: String) {
        if self.closed {
            return;
        }
        if self.pending.len() >= LIVE_MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(LiveSentence { seq, src, text });
    }

    fn pop(&mut self) -> Option<LiveSentence> {
        self.pending.pop_front()
    }

    /// Reserve the dock for `seq`: only a sentence newer than the last displayed one may
    /// replace it, so an older line can never come back after a newer one was shown.
    fn claim_display(&mut self, seq: u64) -> bool {
        if self.closed || seq <= self.displayed {
            return false;
        }
        self.displayed = seq;
        true
    }

    /// Stop subtitles: drop every pending sentence, clear the Gemini context and refuse new ones.
    fn close(&mut self) {
        self.closed = true;
        self.pending.clear();
        self.recent.clear();
    }

    /// Remember a handled source line as context for the next translation (newest last).
    fn push_context(&mut self, line: String) {
        if self.closed {
            return;
        }
        let line = line.trim().to_string();
        if line.is_empty() {
            return;
        }
        while self.recent.len() >= LIVE_CONTEXT_LINES {
            self.recent.pop_front();
        }
        self.recent.push_back(line);
    }

    /// Previous source lines (oldest first), or empty right after a start / stop.
    fn context(&self) -> Vec<String> {
        self.recent.iter().cloned().collect()
    }
}

struct LivePipeline {
    queue: Mutex<LiveQueue>,
    ready: Condvar,
}

impl LivePipeline {
    fn new() -> Self {
        Self {
            queue: Mutex::new(LiveQueue::default()),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, LiveQueue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, seq: u64, src: String, text: String) {
        self.lock().push(seq, src, text);
        self.ready.notify_one();
    }

    fn close(&self) {
        self.lock().close();
        self.ready.notify_all();
    }

    fn push_context(&self, line: String) {
        self.lock().push_context(line);
    }

    fn context(&self) -> Vec<String> {
        self.lock().context()
    }
}

/// Keep at most `LIVE_MAX_CHUNKS` waiting chunks; the oldest is dropped when a newer arrives.
fn queue_live_chunk(chunks: &mut VecDeque<Vec<f32>>, pcm: Vec<f32>) {
    while chunks.len() >= LIVE_MAX_CHUNKS {
        chunks.pop_front();
    }
    chunks.push_back(pcm);
}

fn mark_live_stream_stopped(state: &Arc<Mutex<AppState>>, gen: u64, live_gen: &Arc<AtomicU64>) {
    let mut st = lock(state);
    if st.live_on && live_gen.load(Ordering::SeqCst) == gen {
        st.live_sub_state = LiveSubState::StreamStopped;
        st.bump();
    }
}

/// Live ASR thread: consumes loopback chunks, transcribes them offline and hands each
/// non-empty sentence to the translate thread. It never performs HTTP itself, so a slow
/// translation never overwrites the next chunk (which used to skip dialogue sentences).
fn live_thread(
    state: Arc<Mutex<AppState>>,
    loaded: SharedLoaded,
    rx: Receiver<LiveEvent>,
    cancel: Arc<AtomicBool>,
    gen: u64,
    live_gen: Arc<AtomicU64>,
    mic_active: Arc<AtomicBool>,
    pipeline: Arc<LivePipeline>,
) {
    let alive = || live_gen.load(Ordering::SeqCst) == gen && !cancel.load(Ordering::Relaxed);
    let mut lang_cache = LiveLangCache::default();
    let mut chunks: VecDeque<Vec<f32>> = VecDeque::with_capacity(LIVE_MAX_CHUNKS);
    let mut seq = 0u64;
    loop {
        if !alive() {
            return;
        }
        // Block for new audio only when nothing is already waiting; otherwise keep working
        // through the queued chunks in FIFO order.
        if chunks.is_empty() {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(LiveEvent::Chunk(pcm)) => queue_live_chunk(&mut chunks, pcm),
                Ok(LiveEvent::Stopped) => mark_live_stream_stopped(&state, gen, &live_gen),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Take anything else already available without waiting (keep at most the newest 3 so
        // the ASR thread never drifts behind permanently).
        loop {
            match rx.try_recv() {
                Ok(LiveEvent::Chunk(pcm)) => queue_live_chunk(&mut chunks, pcm),
                Ok(LiveEvent::Stopped) => mark_live_stream_stopped(&state, gen, &live_gen),
                Err(_) => break,
            }
        }
        let Some(pcm) = chunks.pop_front() else {
            continue;
        };
        // Mic dictation has priority: pause loopback processing until it finishes.
        while mic_active.load(Ordering::SeqCst) {
            if !alive() {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        if !alive() {
            return;
        }
        let Some((text, src)) =
            transcribe_live_chunk(&state, &loaded, &pcm, gen, &live_gen, &mut lang_cache)
        else {
            continue;
        };
        seq += 1;
        pipeline.push(seq, src, text);
    }
}

/// Live translate thread: pops queued sentences in FIFO order, translates them (when the
/// sentence is not already in the target language) and updates the dock strictly in order.
fn live_translate_thread(
    state: Arc<Mutex<AppState>>,
    pipeline: Arc<LivePipeline>,
    cancel: Arc<AtomicBool>,
    gen: u64,
    live_gen: Arc<AtomicU64>,
) {
    let alive = || live_gen.load(Ordering::SeqCst) == gen && !cancel.load(Ordering::Relaxed);
    loop {
        let job = {
            let mut q = pipeline.lock();
            loop {
                if q.closed || !alive() {
                    return;
                }
                if let Some(j) = q.pop() {
                    break j;
                }
                let (guard, _) = pipeline
                    .ready
                    .wait_timeout(q, Duration::from_millis(200))
                    .unwrap_or_else(|e| e.into_inner());
                q = guard;
            }
        };
        if !alive() {
            return;
        }
        let (target, proxy, gemini_key) = {
            let st = lock(&state);
            (st.translate_to, st.proxy.clone(), st.gemini_key.clone())
        };
        // Previous source lines (cleared whenever subtitles stop) give Gemini context for
        // idiomatic translations across short 1.2 s chunks.
        let context = if gemini_key.trim().is_empty() {
            Vec::new()
        } else {
            pipeline.context()
        };
        let context_line = job.text.clone();
        let (out_text, offline) = if job.src.eq_ignore_ascii_case(target.code()) {
            (job.text, false) // already in the target language: show the transcript directly
        } else {
            // Slow HTTP happens on this thread only; the ASR thread keeps transcribing and
            // queuing sentences while it waits for the response.
            let res = crate::translate::translate_live(
                &job.text,
                &job.src,
                target.code(),
                &proxy,
                &gemini_key,
                &context,
            );
            match res {
                Ok(t) if !t.text.trim().is_empty() => (t.text.trim().to_string(), false),
                // Offline / rate-limited: keep the original line with the subtle `• offline` tag.
                _ => (job.text, true),
            }
        };
        // This source line becomes context for the next chunk.
        pipeline.push_context(context_line);
        if !alive() {
            return;
        }
        let mut q = pipeline.lock();
        if !q.claim_display(job.seq) {
            continue;
        }
        let mut st = lock(&state);
        if st.live_on {
            st.live_sub_rtl = crate::util::has_persian(&out_text);
            st.live_sub_text = out_text;
            st.live_sub_offline = offline;
            st.bump();
        }
    }
}

/// Transcribe one 16 kHz mono chunk offline and return the trimmed text plus its source
/// language, or None for silence / an empty or stale result.
fn transcribe_live_chunk(
    state: &Arc<Mutex<AppState>>,
    loaded: &SharedLoaded,
    pcm16k: &[f32],
    gen: u64,
    live_gen: &Arc<AtomicU64>,
    lang_cache: &mut LiveLangCache,
) -> Option<(String, String)> {
    if pcm16k.len() < 1600 {
        return None; // shorter than 100 ms
    }
    let mut padded = Vec::with_capacity(pcm16k.len() + 3200);
    padded.extend(std::iter::repeat(0.0f32).take(800));
    padded.extend_from_slice(pcm16k);
    padded.extend(std::iter::repeat(0.0f32).take(2400));

    let pref = {
        let st = lock(state);
        st.lang
    };
    let transcribed = {
        let guard = rd(loaded);
        let Some(l) = guard.as_ref() else {
            return None;
        };
        // Auto (EN/FA/TR) only when the Turkish model is actually loaded; single-language
        // choices are respected (falling back to Auto when Turkish is missing).
        let choice = match pref {
            LangChoice::Fa => LangChoice::Fa,
            LangChoice::En => LangChoice::En,
            LangChoice::Tr => {
                if l.tr.is_some() {
                    LangChoice::Tr
                } else {
                    LangChoice::Auto
                }
            }
            LangChoice::Auto => LangChoice::Auto,
            LangChoice::Auto3 => {
                if l.tr.is_some() {
                    LangChoice::Auto3
                } else {
                    LangChoice::Auto
                }
            }
        };
        match choice {
            // Manual single-language selection is respected immediately and clears the cache.
            LangChoice::Fa | LangChoice::En | LangChoice::Tr => {
                lang_cache.reset();
                transcribe(l, &padded, choice)
            }
            // Continuous video: reuse the last tinylid pick instead of re-running it on
            // every short ~1.2 s chunk.
            LangChoice::Auto | LangChoice::Auto3 => {
                transcribe_live_auto(l, &padded, choice, lang_cache)
            }
        }
    };
    let Ok((text, src)) = transcribed else {
        return None;
    };
    let text = text.trim().to_string();
    if text.is_empty() || live_gen.load(Ordering::SeqCst) != gen {
        return None;
    }
    Some((text, src))
}

/// Offline dictation result: history + clipboard + auto-paste, exactly as before.
fn finish_dictation(state: &Arc<Mutex<AppState>>, text: &str, src: &str, auto_paste: bool) {
    // Save to the 5-day rolling history (prunes expired entries atomically).
    crate::history::append(text, src);
    // 1) Always put the UTF-8 text on the Windows clipboard FIRST.
    let copied = paste::set_clipboard_text(text);
    // 2) Wait ~100 ms so RDP (mstsc.exe) clipboard redirection can sync to the remote
    //    session before paste arrives, then send Ctrl+V if auto-paste is on.
    let mut pasted = false;
    if copied && auto_paste {
        std::thread::sleep(Duration::from_millis(100));
        pasted = paste::send_paste();
    }
    let lang_note = match src {
        "fa" => " — language: Persian",
        "en" => " — language: English",
        "tr" => " — language: Turkish",
        _ => "",
    };
    let mut st = lock(state);
    st.last_text = text.to_string();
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

/// Direct Speak-to-Translate tail: online, text-only. Never blocks or breaks offline dictation.
#[allow(clippy::too_many_arguments)]
fn translate_and_paste(
    state: &Arc<Mutex<AppState>>,
    text: &str,
    src: &str,
    target: TranslateTo,
    auto_paste: bool,
    proxy: &str,
    gemini_key: &str,
) {
    {
        let mut st = lock(state);
        st.phase = Phase::Transcribing;
        st.status_line = "Translating…".into();
        st.overlay = Some("Translating…".into());
        st.overlay_until = None;
        st.bump();
    }
    // First use of translation lazily starts the tinytranslate pack download in the background;
    // this call itself falls back to Gemini / the online chain if the packs are not ready yet.
    trigger_local_translator_download(state);
    // Priority #1 is the local tinytranslate engine (when its packs are on disk); then optional
    // Gemini when a key is saved, then Google / MyMemory / Lingva.
    let result = crate::translate::translate(text, src, target.code(), proxy, gemini_key);
    let tag = format!("{src} → {}", target.code());
    match result {
        Ok(tr) if !tr.text.trim().is_empty() => {
            let translated = tr.text.trim().to_string();
            crate::history::append(&translated, &tag);
            let copied = paste::set_clipboard_text(&translated);
            let mut pasted = false;
            if copied && auto_paste {
                std::thread::sleep(Duration::from_millis(100));
                pasted = paste::send_paste();
            }
            let mut st = lock(state);
            st.last_text = translated;
            st.phase = Phase::Ready;
            st.recording_since = None;
            let (line, overlay) = if pasted {
                (
                    format!("Translated ✓ — {tag} · via {}", tr.provider),
                    "Translated ✓".to_string(),
                )
            } else if copied {
                (
                    format!(
                        "Translated ({tag} · via {}) — copied, press Ctrl+Shift+V to paste",
                        tr.provider
                    ),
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
        other => {
            // Translation failed (no internet / timeout / HTTP error / bad proxy) or came back empty:
            // keep the ORIGINAL transcript on the clipboard and never paste a wrong-language guess.
            let proxy_err = matches!(&other, Err(e) if e.starts_with("proxy"));
            crate::history::append(text, src);
            let copied = paste::set_clipboard_text(text);
            let mut st = lock(state);
            st.last_text = text.to_string();
            st.phase = Phase::Ready;
            st.recording_since = None;
            let (line, overlay) = if proxy_err {
                if copied {
                    (
                        "Translation failed — check the proxy setting — original copied".to_string(),
                        "⚠ Proxy error — original copied".to_string(),
                    )
                } else {
                    (
                        "Translation failed — check the proxy setting".to_string(),
                        "⚠ Proxy error".to_string(),
                    )
                }
            } else if copied {
                (
                    "Translation offline — original copied".to_string(),
                    "Translation offline — original copied".to_string(),
                )
            } else {
                (
                    "Translation offline — clipboard unavailable".to_string(),
                    "⚠ Translation offline".to_string(),
                )
            };
            st.status_line = line;
            st.overlay = Some(overlay);
            st.overlay_until = Some(Instant::now() + Duration::from_millis(2600));
            st.bump();
        }
    }
}

/// Download (if missing) and load the core models.
fn prepare_models(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<Loaded, String> {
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
        let label = format!("{} ({}/{})", f.gz, i + 1, FILES.len());
        let status = format!("Downloading models… ({}/{})", i + 1, FILES.len());
        let mut last_err = String::new();
        let mut ok = false;
        for base in [HF_BASE, GH_BASE, BACKUP_BASE] {
            let url = format!("{base}{}", f.gz);
            match download_and_gunzip(state, &url, &dest, &label, &status) {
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

fn tr_file_ready(dir: &Path) -> bool {
    let dest = dir.join(TR_FILE_RAW);
    dest.exists() && fs::metadata(&dest).map(|m| m.len() > 1024).unwrap_or(false)
}

/// Download the optional Turkish model if it is not on disk yet (HF first, GitHub raw fallback).
fn ensure_tr_file(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<(), String> {
    let _ = fs::create_dir_all(dir);
    if tr_file_ready(dir) {
        return Ok(());
    }
    let dest = dir.join(TR_FILE_RAW);
    let mut last_err = String::new();
    for base in [HF_BASE, GH_BASE, BACKUP_BASE] {
        let url = format!("{base}{TR_FILE_GZ}");
        match download_and_gunzip(
            state,
            &url,
            &dest,
            TR_FILE_GZ,
            "Downloading Turkish model…",
        ) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e,
        }
    }
    Err(format!("Download of {TR_FILE_GZ} failed: {last_err}"))
}

fn load_tr_models(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<tinyasr::Models, String> {
    {
        let mut st = lock(state);
        st.phase = Phase::Loading;
        st.status_line = "Loading Turkish model…".into();
        st.bump();
    }
    let asr = dir.join(TR_FILE_RAW);
    let vad = dir.join("silero_vad.onnx");
    let mut models =
        tinyasr::Models::load_file(&asr, &vad).map_err(|e| format!("Model load error: {e}"))?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    models.set_threads(threads);
    let langs = models.langs();
    if !langs.iter().any(|l| l.eq_ignore_ascii_case("tr")) {
        return Err(format!("tr-az model does not contain tr: {langs:?}"));
    }
    Ok(models)
}

/// Download (if missing) and load the Turkish model.
fn prepare_tr(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<tinyasr::Models, String> {
    ensure_tr_file(state, dir)?;
    load_tr_models(state, dir)
}

fn download_and_gunzip(
    state: &Arc<Mutex<AppState>>,
    url: &str,
    dest: &Path,
    label: &str,
    status: &str,
) -> Result<(), String> {
    {
        let mut st = lock(state);
        st.phase = Phase::Downloading;
        st.dl_file = label.to_string();
        st.dl_frac = 0.0;
        st.dl_detail = String::new();
        st.status_line = status.to_string();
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
        label: label.to_string(),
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
    label: String,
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
            st.dl_file = self.label.clone();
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
    let agent = crate::util::wide(&format!("Nava/{}", env!("CARGO_PKG_VERSION")));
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

fn load_models(state: &Arc<Mutex<AppState>>, dir: &Path) -> Result<Loaded, String> {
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

    let mut models =
        tinyasr::Models::load_file(&asr, &vad).map_err(|e| format!("Model load error: {e}"))?;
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
    Ok(Loaded {
        en_fa: models,
        tr: None,
        lid,
    })
}

/// How many consecutive live chunks may reuse the cached language before tinylid is asked again.
const LIVE_LANG_RECHECK_EVERY: u32 = 4;
/// Below this tinylid confidence the cached language is not trusted for the next chunk.
const LIVE_LANG_MIN_CONF: f32 = 0.80;
/// A silence gap this long between chunks (pause / new video) forgets the cached language.
const LIVE_LANG_MAX_GAP: Duration = Duration::from_secs(8);

/// Live-subtitle language fast-path: on continuous speech from the same video, tinylid is
/// only re-run every ~4th chunk (or after an empty/tiny transcript, a long pause, or when the
/// language setting changes) instead of on every short ~2 s chunk.
#[derive(Default)]
struct LiveLangCache {
    choice: Option<LangChoice>,
    lang: Option<&'static str>,
    conf: f32,
    since_check: u32,
    last_chunk: Option<Instant>,
}

impl LiveLangCache {
    fn reset(&mut self) {
        *self = LiveLangCache::default();
    }
}

fn static_lang(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" => Some("en"),
        "fa" => Some("fa"),
        "tr" => Some("tr"),
        _ => None,
    }
}

/// Live fast-path for `Auto` / `Auto3`: reuse the last tinylid pick for up to
/// `LIVE_LANG_RECHECK_EVERY` chunks while its confidence was high. A language setting change
/// or an empty/tiny transcript forces a fresh tinylid check on the next chunk.
fn transcribe_live_auto(
    loaded: &Loaded,
    pcm: &[f32],
    choice: LangChoice,
    cache: &mut LiveLangCache,
) -> Result<(String, String), String> {
    if cache.choice != Some(choice) {
        *cache = LiveLangCache {
            choice: Some(choice),
            ..Default::default()
        };
    }
    // A long silence between chunks usually means a new scene or a new video: re-detect.
    let now = Instant::now();
    if cache
        .last_chunk
        .is_some_and(|t| now.duration_since(t) > LIVE_LANG_MAX_GAP)
    {
        cache.lang = None;
        cache.conf = 0.0;
        cache.since_check = LIVE_LANG_RECHECK_EVERY;
    }
    cache.last_chunk = Some(now);
    let mut cands: Vec<&str> = vec!["en", "fa"];
    if choice == LangChoice::Auto3 && loaded.tr.is_some() {
        cands.push("tr");
    }
    let need_detect = cache.lang.is_none()
        || cache.since_check >= LIVE_LANG_RECHECK_EVERY
        || cache.conf < LIVE_LANG_MIN_CONF;
    if need_detect {
        cache.since_check = 0;
        match loaded.lid.as_ref().and_then(|m| m.detect(pcm, &cands)) {
            Some((code, conf)) => {
                cache.lang = static_lang(&code);
                cache.conf = if cache.lang.is_some() { conf } else { 0.0 };
            }
            None => {
                cache.lang = None;
                cache.conf = 0.0;
            }
        }
    }
    let lang = cache.lang.unwrap_or("fa");
    cache.since_check = cache.since_check.saturating_add(1);
    let text = transcribe_in(loaded, pcm, lang)?;
    if text.trim().chars().count() < 2 {
        // Empty/tiny transcript: don't trust the cache, re-check tinylid on the next chunk.
        cache.conf = 0.0;
        cache.since_check = LIVE_LANG_RECHECK_EVERY;
    }
    Ok((text, lang.to_string()))
}

/// Transcribe with an already-decided language (`"en"`, `"fa"`, `"tr"`) — no tinylid call.
fn transcribe_in(loaded: &Loaded, pcm: &[f32], lang: &str) -> Result<String, String> {
    let models: &tinyasr::Models = if lang == "tr" {
        loaded
            .tr
            .as_ref()
            .ok_or_else(|| "Turkish model is not loaded".to_string())?
    } else {
        &loaded.en_fa
    };
    let mut tr = tinyasr::Transcription::new(models, lang, tinyasr::DEFAULT_BEAM)
        .map_err(|e| e.to_string())?;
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
    Ok(out.trim().to_string())
}

/// Transcribe 16 kHz mono audio. Returns (text, source language code).
fn transcribe(loaded: &Loaded, pcm: &[f32], choice: LangChoice) -> Result<(String, String), String> {
    let lang: String = match choice {
        LangChoice::Fa => "fa".to_string(),
        LangChoice::En => "en".to_string(),
        LangChoice::Tr => "tr".to_string(),
        LangChoice::Auto | LangChoice::Auto3 => {
            let mut cands: Vec<&str> = vec!["en", "fa"];
            if choice == LangChoice::Auto3 && loaded.tr.is_some() {
                cands.push("tr");
            }
            let pick = loaded
                .lid
                .as_ref()
                .and_then(|m| m.detect(pcm, &cands))
                .map(|(l, _p)| l);
            pick.unwrap_or_else(|| "fa".to_string())
        }
    };
    let text = transcribe_in(loaded, pcm, &lang)?;
    Ok((text, lang))
}

/// Offline self-test of the live subtitle ASR→translate queue (no audio device, model or
/// network needed): FIFO order, bounded overflow, monotonic dock updates and clean drain.
pub fn live_queue_selftest() -> Result<String, String> {
    // 1) Normal dialogue while HTTP is busy: three sentences queue up in FIFO order, none dropped.
    let mut q = LiveQueue::default();
    for i in 1..=3u64 {
        q.push(i, "en".into(), format!("line {i}"));
    }
    let mut order = Vec::new();
    while let Some(j) = q.pop() {
        order.push(j.seq);
    }
    if order != vec![1, 2, 3] {
        return Err(format!("FIFO order broken: {order:?}"));
    }

    // 2) Genuine overflow (5 arrivals, 3 pending max): only the oldest pending sentence drops.
    for i in 10..=14u64 {
        q.push(i, "en".into(), format!("line {i}"));
    }
    let mut kept = Vec::new();
    while let Some(j) = q.pop() {
        kept.push(j.seq);
    }
    if kept != vec![12, 13, 14] {
        return Err(format!("overflow kept {kept:?} instead of [12, 13, 14]"));
    }

    // 3) Dock ordering: only a sentence newer than the last displayed one may replace it.
    for (seq, want) in [(4u64, true), (5, true), (4, false), (5, false), (7, true), (6, false)] {
        if q.claim_display(seq) != want {
            return Err(format!("claim_display({seq}) should be {want}"));
        }
    }

    // 4) Waiting loopback chunks are capped to the newest 3.
    let mut chunks: VecDeque<Vec<f32>> = VecDeque::new();
    for i in 0..5u32 {
        queue_live_chunk(&mut chunks, vec![i as f32]);
    }
    let chunk_ids: Vec<f32> = chunks.into_iter().map(|c| c[0]).collect();
    if chunk_ids != vec![2.0, 3.0, 4.0] {
        return Err(format!("chunk queue kept {chunk_ids:?} instead of [2.0, 3.0, 4.0]"));
    }

    // 5) Turning Live subtitles off drains the queue and rejects anything stale afterwards.
    q.push(8, "en".into(), "line 8".into());
    q.close();
    if q.pop().is_some() || q.claim_display(9) {
        return Err("closed queue still handed out work".into());
    }
    q.push(10, "en".into(), "line 10".into());
    if q.pop().is_some() {
        return Err("closed queue accepted a new sentence".into());
    }

    // 6) Gemini context keeps only the last 2 source lines and is cleared when subtitles stop.
    let mut cq = LiveQueue::default();
    for line in ["one", "two", "three"] {
        cq.push_context(line.into());
    }
    if cq.context() != vec!["two".to_string(), "three".to_string()] {
        return Err(format!("context kept {:?} instead of [two, three]", cq.context()));
    }
    cq.close();
    if !cq.context().is_empty() {
        return Err("context not cleared on stop".into());
    }
    cq.push_context("late".into());
    if !cq.context().is_empty() {
        return Err("closed queue accepted context".into());
    }

    Ok("live_queue_ok fifo=3 overflow_kept=3 ordered_dock=seq7 chunk_queue_kept=3 drained=ok\n"
        .to_string())
}

/// Headless verification used by CI: download/load models, run tinyasr end-to-end on 1.5 s of audio.
pub fn selftest() -> Result<String, String> {
    let state = Arc::new(Mutex::new(AppState::new()));
    let dir = models_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create models dir: {e}"))?;
    let mut log = String::new();
    log.push_str(&format!("models_dir={}\n", dir.display()));

    // Offline checks for the translation fallback chain: proxy parsing + every provider's reply.
    log.push_str(&crate::translate::parser_selftest()?);
    log.push('\n');

    // Offline check of the live-subtitles VAD chunker (no audio output device needed).
    log.push_str(&crate::loopback::chunker_selftest()?);
    log.push('\n');

    // Offline check of the YouTube caption extractor / merger / SRT / player HTML builder.
    log.push_str(&crate::youtube::selftest()?);
    log.push('\n');

    // Offline check of the live ASR → translate FIFO queue (no audio device or network needed).
    log.push_str(&live_queue_selftest()?);
    log.push('\n');

    // Local tinytranslate engine: download/load packs, run real offline translations in
    // en/fa/tr, verify Local is Priority #1 for both paths and that the online chain falls back.
    log.push_str(&crate::localtr::selftest()?);
    log.push('\n');

    ensure_models(&state, &dir)?;
    log.push_str("download_ok\n");

    let mut loaded = load_models(&state, &dir)?;
    log.push_str(&format!("load_ok langs={:?}\n", loaded.en_fa.langs()));
    log.push_str(&format!("tinylid={}\n", loaded.lid.is_some()));
    if loaded.lid.is_none() {
        return Err("tinylid model failed to load (auto language mode unavailable)".into());
    }
    if let Some(m) = loaded.lid.as_ref() {
        let has_tr = m.languages().iter().any(|l| l.eq_ignore_ascii_case("tr"));
        log.push_str(&format!("tinylid_has_tr={has_tr}\n"));
        if !has_tr {
            return Err("tinylid model lacks Turkish (tr) for Auto (EN/FA/TR)".into());
        }
    }

    // Turkish model (lazy path): download + load + verify it contains "tr".
    let tr_models = prepare_tr(&state, &dir)?;
    log.push_str(&format!(
        "tr_download_load_ok langs={:?}\n",
        tr_models.langs()
    ));
    loaded.tr = Some(tr_models);

    // 1.5 s of low-level noise (so VAD/resampler/model paths execute without being pure digital zero)
    let n = 16000 * 3 / 2;
    let pcm: Vec<f32> = (0..n)
        .map(|i| ((i as f32) * 0.03).sin() * 0.0005)
        .collect();

    let t0 = Instant::now();
    let (text, src) = transcribe(&loaded, &pcm, LangChoice::Fa)?;
    log.push_str(&format!(
        "transcribe_ok ms={} lang={} text_len={}\n",
        t0.elapsed().as_millis(),
        src,
        text.chars().count()
    ));

    if let Some(m) = loaded.lid.as_ref() {
        let det = m.detect(&pcm, &["en", "fa"]);
        match &det {
            Some((l, p)) => log.push_str(&format!("lid_silence lang={} p={:.3}\n", l, p)),
            None => log.push_str("lid_silence lang=none\n"),
        }
    }

    // Turkish model end-to-end: must accept "tr" and run on the same noise.
    let t_tr = Instant::now();
    let (tr_text, tr_src) = transcribe(&loaded, &pcm, LangChoice::Tr)?;
    log.push_str(&format!(
        "transcribe_tr_ok ms={} lang={} text_len={}\n",
        t_tr.elapsed().as_millis(),
        tr_src,
        tr_text.chars().count()
    ));

    // Real speech check: a public-domain 11 s English clip (whisper.cpp samples/jfk.wav, 16 kHz mono s16).
    let wav = read_wav_mono16(include_bytes!("../assets/selftest_jfk.wav"))
        .ok_or_else(|| "embedded selftest wav could not be parsed".to_string())?;
    log.push_str(&format!("wav_samples={} ({:.1}s)\n", wav.len(), wav.len() as f32 / 16000.0));
    if let Some(m) = loaded.lid.as_ref() {
        match m.detect(&wav, &["en", "fa", "tr"]) {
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
    let (text, _) = transcribe(&loaded, &wav, LangChoice::En)?;
    log.push_str(&format!(
        "transcribe_en ms={} text={:?}\n",
        t1.elapsed().as_millis(),
        text
    ));
    let low = text.to_lowercase();
    if !low.contains("country") || !low.contains("american") {
        return Err(format!("unexpected English transcription: {text:?}"));
    }
    let (fa_text, _) = transcribe(&loaded, &wav, LangChoice::Fa)?;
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
