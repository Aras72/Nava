//! Nava Web — WebAssembly wrapper for the local `tinytranslate` engine.
//!
//! C ABI without wasm-bindgen: the host copies model pack bytes into wasm memory (`nava_alloc`),
//! loads the shared core once (`tt_core_load`), builds one directed translator from
//! `<src>`, `<src>_in`, `<tgt>`, `<tgt>_out` (`tt_translator_load`), and translates text with
//! `tt_translate` (result read via `nava_result_ptr` / `nava_result_len`).
//!
//! Built with `cargo build --release --target wasm32-unknown-unknown` (see `web-wasm/build.sh`).

#![allow(unsafe_code)]

use core::slice;
use std::alloc::{alloc, dealloc, Layout};
use std::sync::{Arc, Mutex};

use tinytranslate::{SharedCore, TranslateOptions, Translator};

/// Version of this wrapper ABI.
const ABI_VERSION: u32 = 1;
const ALIGN: usize = 8;
/// Nava's interactive quality beam (same as the Windows/Android apps): batched beam 2.
const DEFAULT_BEAM: usize = 2;

struct State {
    core: Option<Arc<SharedCore>>,
    translator: Option<Translator>,
    result: Vec<u8>,
    error: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State {
    core: None,
    translator: None,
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

// ---------------------------------------------------------------------------
// Results / errors
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn nava_result_ptr() -> *const u8 {
    STATE.lock().map(|st| st.result.as_ptr()).unwrap_or(core::ptr::null())
}

#[no_mangle]
pub extern "C" fn nava_result_len() -> usize {
    STATE.lock().map(|st| st.result.len()).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn nava_error_ptr() -> *const u8 {
    STATE.lock().map(|st| st.error.as_ptr()).unwrap_or(core::ptr::null())
}

#[no_mangle]
pub extern "C" fn nava_error_len() -> usize {
    STATE.lock().map(|st| st.error.len()).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn nava_clear() {
    if let Ok(mut st) = STATE.lock() {
        st.result = Vec::new();
        st.error = Vec::new();
    }
}

// ---------------------------------------------------------------------------
// tinytranslate API
// ---------------------------------------------------------------------------

/// `(tinytranslate::version() << 16) | ABI_VERSION`.
#[no_mangle]
pub extern "C" fn tt_version() -> u32 {
    (tinytranslate::version() << 16) | ABI_VERSION
}

/// Load `core.ttpack` into the shared-core slot (replaces any previous core and translator).
/// Returns 1 on success, 0 on failure (reason in `nava_error_*`).
#[no_mangle]
pub unsafe extern "C" fn tt_core_load(ptr: *const u8, len: usize) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.translator = None;
    st.core = None;
    st.error.clear();
    let Some(bytes) = (unsafe { raw_bytes(ptr, len) }) else {
        set_error(&mut st, "missing core bytes");
        return 0;
    };
    match SharedCore::from_bytes(bytes) {
        Ok(core) => {
            st.core = Some(Arc::new(core));
            1
        }
        Err(e) => {
            set_error(&mut st, &e);
            0
        }
    }
}

/// Free the shared core and the current translator.
#[no_mangle]
pub extern "C" fn tt_core_unload() {
    if let Ok(mut st) = STATE.lock() {
        st.translator = None;
        st.core = None;
        st.result = Vec::new();
        st.error = Vec::new();
    }
}

/// 1 when the shared core is loaded, 0 otherwise.
#[no_mangle]
pub extern "C" fn tt_core_loaded() -> i32 {
    STATE.lock().map(|st| if st.core.is_some() { 1 } else { 0 }).unwrap_or(0)
}

/// Build the translator for one direction from `<src>` + `<src>_in` + `<tgt>` + `<tgt>_out`
/// packs, reusing the loaded core. Replaces any previous translator. Returns 1 on success.
#[no_mangle]
pub unsafe extern "C" fn tt_translator_load(
    src_emb_ptr: *const u8,
    src_emb_len: usize,
    src_in_ptr: *const u8,
    src_in_len: usize,
    tgt_emb_ptr: *const u8,
    tgt_emb_len: usize,
    tgt_out_ptr: *const u8,
    tgt_out_len: usize,
) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.translator = None; // free the previous direction first
    st.error.clear();
    let Some(core) = st.core.clone() else {
        set_error(&mut st, "shared core is not loaded");
        return 0;
    };
    let (Some(src_emb), Some(src_in), Some(tgt_emb), Some(tgt_out)) = (
        unsafe { raw_bytes(src_emb_ptr, src_emb_len) },
        unsafe { raw_bytes(src_in_ptr, src_in_len) },
        unsafe { raw_bytes(tgt_emb_ptr, tgt_emb_len) },
        unsafe { raw_bytes(tgt_out_ptr, tgt_out_len) },
    ) else {
        set_error(&mut st, "missing language pack bytes");
        return 0;
    };
    match Translator::from_shared_and_bytes(core, src_emb, src_in, tgt_emb, tgt_out) {
        Ok(tr) => {
            st.translator = Some(tr);
            1
        }
        Err(e) => {
            set_error(&mut st, &e);
            0
        }
    }
}

/// Free the current translator (the shared core stays loaded).
#[no_mangle]
pub extern "C" fn tt_translator_unload() {
    if let Ok(mut st) = STATE.lock() {
        st.translator = None;
        st.result = Vec::new();
        st.error = Vec::new();
    }
}

/// 1 when a translator is loaded, 0 otherwise.
#[no_mangle]
pub extern "C" fn tt_translator_loaded() -> i32 {
    STATE.lock().map(|st| if st.translator.is_some() { 1 } else { 0 }).unwrap_or(0)
}

/// "src>tgt" of the loaded translator (e.g. "en>fa"), or "" when none is loaded.
#[no_mangle]
pub extern "C" fn tt_pair() -> i32 {
    let Ok(mut st) = STATE.lock() else { return 0 };
    let Some(tr) = st.translator.as_ref() else {
        st.result.clear();
        return 0;
    };
    let pair = std::format!("{}>{}", tr.src_lang(), tr.tgt_lang());
    set_result(&mut st, &pair);
    1
}

/// Translate UTF-8 `text` with the loaded translator. `beam` 0 uses Nava's default (2), 1 is greedy.
/// `is_html` non-zero preserves Telegram-style HTML tags. Writes UTF-8 to the result buffer.
/// Returns 1 on success, 0 on failure (reason in `nava_error_*`).
#[no_mangle]
pub unsafe extern "C" fn tt_translate(
    text_ptr: *const u8,
    text_len: usize,
    beam: u32,
    is_html: i32,
    ctrl_mask: u32,
) -> i32 {
    let mut st = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    st.result.clear();
    st.error.clear();
    let Some(bytes) = (unsafe { raw_bytes(text_ptr, text_len) }) else {
        set_error(&mut st, "missing text");
        return 0;
    };
    let Ok(text) = core::str::from_utf8(bytes) else {
        set_error(&mut st, "text is not valid UTF-8");
        return 0;
    };
    let opt = TranslateOptions {
        is_html: is_html != 0,
        beam: if beam == 0 { DEFAULT_BEAM } else { (beam as usize).clamp(1, 8) },
        ctrl_mask: (ctrl_mask & 0xFFFF) as u16,
        ..TranslateOptions::default()
    };
    let Some(tr) = st.translator.as_ref() else {
        set_error(&mut st, "translator is not loaded");
        return 0;
    };
    let out = tr.translate_with_options(text, opt);
    set_result(&mut st, &out);
    1
}
