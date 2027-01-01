//! Nava Web — WebAssembly wrapper for the local `tinyasr` speech engine.
//!
//! Exposes a tiny, dependency-free C ABI (no wasm-bindgen) for `web/js/engine-worker.js`:
//! the host allocates a buffer with [`nava_alloc`], copies model bytes or 16 kHz mono f32 samples
//! into wasm memory, calls the engine, and reads the UTF-8 result with [`nava_result_ptr`] /
//! [`nava_result_len`]. Errors are reported the same way through `nava_error_*`.
//!
//! Two ways to transcribe a recording:
//! - streaming: `asr_record_start` → `asr_record_push` (as microphone chunks arrive) → `asr_record_finish`
//! - one-shot: `asr_transcribe` (whole PCM buffer at once)
//!
//! Built with `cargo build --release --target wasm32-unknown-unknown` (see `web-wasm/build.sh`).

#![allow(unsafe_code)]

use core::slice;
use std::alloc::{alloc, dealloc, Layout};
use std::sync::Mutex;

use tinyasr::{Files, Models, Transcription};

/// Version of this wrapper ABI (bump when exported functions or their meaning change).
const ABI_VERSION: u32 = 1;
/// Every buffer handed to the host is 8-byte aligned (f32 samples, u64, etc.).
const ALIGN: usize = 8;

struct State {
    /// Leaked `Models` so a `Transcription<'static>` can borrow it while the state is locked.
    models: Option<&'static Models>,
    active: Option<Transcription<'static>>,
    result: Vec<u8>,
    error: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State {
    models: None,
    active: None,
    result: Vec::new(),
    error: Vec::new(),
});

fn set_error(st: &mut State, msg: &str) {
    st.error.clear();
    st.error.extend_from_slice(msg.as_bytes());
}

fn set_result(st: &mut State, text: &str) {
    st.result.clear();
    st.result.extend_from_slice(text.as_bytes());
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

/// Allocate `size` bytes inside wasm memory. Returns 0 on failure or when `size == 0`.
#[no_mangle]
pub extern "C" fn nava_alloc(size: usize) -> *mut u8 {
    if size == 0 {
        return core::ptr::null_mut();
    }
    match Layout::from_size_align(size, ALIGN) {
        Ok(layout) => unsafe { alloc(layout) },
        Err(_) => core::ptr::null_mut(),
    }
}

/// Free a buffer obtained from [`nava_alloc`] with the same `size`.
#[no_mangle]
pub unsafe extern "C" fn nava_free(ptr: *mut u8, size: usize) {
    if ptr.is_null() || size == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(size, ALIGN) {
        unsafe { dealloc(ptr, layout) };
    }
}

unsafe fn raw_bytes<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if ptr.is_null() || len == 0 {
        None
    } else {
        Some(unsafe { slice::from_raw_parts(ptr, len) })
    }
}

unsafe fn raw_str<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    let b = unsafe { raw_bytes(ptr, len) }?;
    core::str::from_utf8(b).ok()
}

// ---------------------------------------------------------------------------
// Results / errors
// ---------------------------------------------------------------------------

/// Pointer to the last result (UTF-8 bytes, valid until the next engine call).
#[no_mangle]
pub extern "C" fn nava_result_ptr() -> *const u8 {
    STATE.lock().map(|st| st.result.as_ptr()).unwrap_or(core::ptr::null())
}

/// Length in bytes of the last result.
#[no_mangle]
pub extern "C" fn nava_result_len() -> usize {
    STATE.lock().map(|st| st.result.len()).unwrap_or(0)
}

/// Pointer to the last error message (UTF-8 bytes, valid until the next engine call).
#[no_mangle]
pub extern "C" fn nava_error_ptr() -> *const u8 {
    STATE.lock().map(|st| st.error.as_ptr()).unwrap_or(core::ptr::null())
}

/// Length in bytes of the last error message.
#[no_mangle]
pub extern "C" fn nava_error_len() -> usize {
    STATE.lock().map(|st| st.error.len()).unwrap_or(0)
}

/// Clear the result and error buffers (releases their memory back to the wasm allocator).
#[no_mangle]
pub extern "C" fn nava_clear() {
    if let Ok(mut st) = STATE.lock() {
        st.result = Vec::new();
        st.error = Vec::new();
    }
}

// ---------------------------------------------------------------------------
// tinyasr API
// ---------------------------------------------------------------------------

/// `(tinyasr::version() << 16) | ABI_VERSION`.
#[no_mangle]
pub extern "C" fn asr_version() -> u32 {
    (tinyasr::version() << 16) | ABI_VERSION
}

fn free_models(st: &mut State) {
    st.active = None; // must be dropped before the models it borrows
    if let Some(m) = st.models.take() {
        // SAFETY: the pointer came from Box::into_raw in asr_load and no transcription borrows it now.
        unsafe { drop(Box::from_raw(m as *const Models as *mut Models)) };
    }
}

/// Load a `.tzf` recognizer plus `silero_vad.onnx` from copied bytes.
/// Returns 1 on success, 0 on failure (reason in `nava_error_*`). Any previously loaded model is freed.
#[no_mangle]
pub unsafe extern "C" fn asr_load(asr_ptr: *const u8, asr_len: usize, vad_ptr: *const u8, vad_len: usize) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.active = None;
    st.error.clear();
    // Free the previous model before parsing the new one so peak RAM stays low.
    free_models(&mut st);
    let (Some(asr), Some(vad)) = (unsafe { raw_bytes(asr_ptr, asr_len) }, unsafe { raw_bytes(vad_ptr, vad_len) }) else {
        set_error(&mut st, "missing model bytes");
        return 0;
    };
    match Models::load(Files { asr, vad }) {
        Ok(m) => {
            st.models = Some(Box::leak(Box::new(m)));
            1
        }
        Err(e) => {
            set_error(&mut st, e);
            0
        }
    }
}

/// Free the loaded model (after which wasm memory can be reused by another model).
#[no_mangle]
pub extern "C" fn asr_unload() {
    if let Ok(mut st) = STATE.lock() {
        free_models(&mut st);
        st.result = Vec::new();
        st.error = Vec::new();
    }
}

/// 1 when a model is loaded, 0 otherwise.
#[no_mangle]
pub extern "C" fn asr_loaded() -> i32 {
    STATE.lock().map(|st| if st.models.is_some() { 1 } else { 0 }).unwrap_or(0)
}

/// Language codes of the loaded model, comma-separated (e.g. "en,fa"), or "" when none is loaded.
/// Returns 1 on success, 0 when no model is loaded.
#[no_mangle]
pub extern "C" fn asr_langs() -> i32 {
    let Ok(mut st) = STATE.lock() else { return 0 };
    let Some(models) = st.models.as_ref() else {
        st.result.clear();
        return 0;
    };
    let list = models.langs().join(",");
    set_result(&mut st, &list);
    1
}

fn join_pieces<'a>(pieces: impl Iterator<Item = Vec<tinyasr::Word>>) -> String {
    let mut out = String::new();
    for words in pieces {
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
    out.trim().to_string()
}

/// Start a streaming transcription (microphone recording). `lang` is one of the model's codes
/// ("en", "fa", "tr", …); `beam` 0 uses the default (4), 1 is greedy. Returns 1 on success.
#[no_mangle]
pub unsafe extern "C" fn asr_record_start(lang_ptr: *const u8, lang_len: usize, beam: u32) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.result.clear();
    st.error.clear();
    st.active = None;
    let Some(lang) = (unsafe { raw_str(lang_ptr, lang_len) }) else {
        set_error(&mut st, "invalid language");
        return 0;
    };
    let Some(models) = st.models else {
        set_error(&mut st, "no model loaded");
        return 0;
    };
    let beam = if beam == 0 { tinyasr::DEFAULT_BEAM } else { beam as usize };
    match Transcription::new(models, lang, beam) {
        Ok(tr) => {
            st.active = Some(tr);
            1
        }
        Err(e) => {
            set_error(&mut st, &e);
            0
        }
    }
}

/// Append 16 kHz mono f32 samples to the active streaming transcription. Returns 1 on success.
#[no_mangle]
pub unsafe extern "C" fn asr_record_push(pcm_ptr: *const f32, pcm_len: usize) -> i32 {
    let Ok(mut st) = STATE.lock() else { return 0 };
    let Some(tr) = st.active.as_mut() else {
        set_error(&mut st, "no active transcription");
        return 0;
    };
    if pcm_ptr.is_null() || pcm_len == 0 {
        return 1;
    }
    let pcm = unsafe { slice::from_raw_parts(pcm_ptr, pcm_len) };
    tr.push(pcm);
    1
}

/// Finish the active streaming transcription, decode the remaining audio and write the UTF-8
/// transcript to the result buffer. Returns 1 on success, 0 on failure.
#[no_mangle]
pub extern "C" fn asr_record_finish() -> i32 {
    let Ok(mut st) = STATE.lock() else { return 0 };
    st.result.clear();
    st.error.clear();
    let Some(mut tr) = st.active.take() else {
        set_error(&mut st, "no active transcription");
        return 0;
    };
    tr.finish();
    let text = join_pieces(tr.by_ref());
    set_result(&mut st, &text);
    1
}

/// Discard an active streaming transcription without decoding it.
#[no_mangle]
pub extern "C" fn asr_record_abort() {
    if let Ok(mut st) = STATE.lock() {
        st.active = None;
    }
}

/// One-shot transcription of a whole 16 kHz mono f32 clip. Writes the plain UTF-8 transcript to the
/// result buffer. Returns 1 on success, 0 on failure.
#[no_mangle]
pub unsafe extern "C" fn asr_transcribe(
    pcm_ptr: *const f32,
    pcm_len: usize,
    lang_ptr: *const u8,
    lang_len: usize,
    beam: u32,
) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.result.clear();
    st.error.clear();
    st.active = None;
    let Some(lang) = (unsafe { raw_str(lang_ptr, lang_len) }) else {
        set_error(&mut st, "invalid language");
        return 0;
    };
    let Some(models) = st.models else {
        set_error(&mut st, "no model loaded");
        return 0;
    };
    let pcm: &[f32] = if pcm_ptr.is_null() || pcm_len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(pcm_ptr, pcm_len) }
    };
    if pcm.is_empty() {
        set_error(&mut st, "no audio");
        return 0;
    }
    let beam = if beam == 0 { tinyasr::DEFAULT_BEAM } else { beam as usize };
    match Transcription::new(models, lang, beam) {
        Ok(mut tr) => {
            tr.push(pcm);
            tr.finish();
            let text = join_pieces(tr.by_ref());
            set_result(&mut st, &text);
            1
        }
        Err(e) => {
            set_error(&mut st, &e);
            0
        }
    }
}
