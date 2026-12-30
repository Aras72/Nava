//! nava-core — JNI bridge for the Nava Android app.
//!
//! Reuses the vendored `tinyasr` (speech recognition + Silero VAD + tinylid language ID)
//! and `tinytranslate` (offline translation) crates directly, so the Android app runs the
//! exact same engine as the Windows build with zero code duplication.
//!
//! Kotlin side: `com.nava.app.NativeBridge` (an `object` with `@JvmStatic external fun`s).
//! All model files are passed already decompressed (the host unzips `.gz` with Android's
//! built-in `GZIPInputStream`), which keeps the Rust dependency tree to `jni` alone.
//!
//! Threading: every call takes one process-wide `Mutex<Core>`, so the Kotlin side may call
//! in from background dispatchers / worker threads without any further synchronization.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{jboolean, jstring};
use jni::JNIEnv;

use tinytranslate::{SharedCore, TranslateOptions, Translator};

const CORE_VERSION: &str = "1.0.0";
const MAX_THREADS: usize = 6;

// ---------------------------------------------------------------------------
// Global engine state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct AsrModels {
    /// `en-fa.tzf` — English + Persian recognizer (plus its end-of-turn head).
    en_fa: Option<tinyasr::Models>,
    /// `tr-az.tzf` — optional Turkish (+ Azerbaijani) recognizer, loaded lazily.
    tr: Option<tinyasr::Models>,
    /// `tinylid.bin` — spoken language identification (en / fa / tr).
    lid: Option<tinyasr::lid::Model>,
}

#[derive(Default)]
struct TranslatorState {
    dir: PathBuf,
    core: Option<Arc<SharedCore>>,
    pairs: HashMap<(String, String), Arc<Translator>>,
}

#[derive(Default)]
struct Core {
    asr: AsrModels,
    tr: Option<TranslatorState>,
    last_error: String,
}

static CORE: OnceLock<Mutex<Core>> = OnceLock::new();

fn core() -> MutexGuard<'static, Core> {
    let m = CORE.get_or_init(|| Mutex::new(Core::default()));
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_THREADS)
}

// ---------------------------------------------------------------------------
// JNI helpers
// ---------------------------------------------------------------------------

fn read_jstring<'local: 'obj_ref, 'obj_ref>(
    env: &mut JNIEnv<'local>,
    s: &'obj_ref JString<'local>,
) -> Option<String> {
    env.get_string(s).ok().map(|js| js.into())
}

fn to_jstring(env: &JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn bool_to_jboolean(v: bool) -> jboolean {
    if v {
        1
    } else {
        0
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

// ---------------------------------------------------------------------------
// Speech recognition (tinyasr)
// ---------------------------------------------------------------------------

fn load_asr(asr: &mut AsrModels, dir: &Path) -> Result<(), String> {
    let asr_path = dir.join("en-fa.tzf");
    let vad_path = dir.join("silero_vad.onnx");
    let lid_path = dir.join("tinylid.bin");

    if !asr_path.is_file() {
        return Err("en-fa.tzf is missing — download the speech models first".to_string());
    }
    if !vad_path.is_file() {
        return Err("silero_vad.onnx is missing — download the speech models first".to_string());
    }

    let mut models = tinyasr::Models::load_file(&asr_path, &vad_path)
        .map_err(|e| format!("speech model load error: {e}"))?;
    let threads = threads();
    models.set_threads(threads);

    let langs = models.langs();
    let has_fa = langs.iter().any(|l| l.eq_ignore_ascii_case("fa"));
    let has_en = langs.iter().any(|l| l.eq_ignore_ascii_case("en"));
    if !has_fa || !has_en {
        return Err(format!(
            "en-fa model does not contain fa/en languages: {langs:?}"
        ));
    }

    // tinylid is optional: without it auto-language falls back to Persian.
    let mut lid: Option<tinyasr::lid::Model> = None;
    if let Ok(bytes) = std::fs::read(&lid_path) {
        if let Ok(mut m) = tinyasr::lid::Model::from_bytes(&bytes) {
            if let Ok(vb) = std::fs::read(&vad_path) {
                let _ = m.set_vad(&vb);
            }
            m.set_threads(threads);
            lid = Some(m);
        }
    }

    asr.en_fa = Some(models);
    asr.lid = lid;
    Ok(())
}

fn load_turkish(asr: &mut AsrModels, dir: &Path) -> Result<(), String> {
    if asr.tr.is_some() {
        return Ok(());
    }
    let tr_path = dir.join("tr-az.tzf");
    let vad_path = dir.join("silero_vad.onnx");
    if !tr_path.is_file() {
        return Err("tr-az.tzf is missing — download the Turkish speech model first".to_string());
    }
    if !vad_path.is_file() {
        return Err("silero_vad.onnx is missing — download the speech models first".to_string());
    }
    let mut models = tinyasr::Models::load_file(&tr_path, &vad_path)
        .map_err(|e| format!("turkish model load error: {e}"))?;
    models.set_threads(threads());
    asr.tr = Some(models);
    Ok(())
}

fn normalize_detected(code: &str) -> Option<&'static str> {
    let c = code.trim().to_ascii_lowercase();
    let base = c.split(['-', '_']).next().unwrap_or("");
    match base {
        "en" => Some("en"),
        "fa" => Some("fa"),
        "tr" | "az" => Some("tr"),
        _ => None,
    }
}

fn detect_language(asr: &AsrModels, pcm: &[f32]) -> Option<&'static str> {
    let mut candidates: Vec<&str> = vec!["en", "fa"];
    if asr.tr.is_some() {
        candidates.push("tr");
    }
    let model = asr.lid.as_ref()?;
    let (code, _conf) = model.detect(pcm, &candidates)?;
    normalize_detected(&code)
}

fn transcribe_pcm(asr: &AsrModels, pcm: &[f32], auto_lang: bool) -> Result<(String, String), String> {
    if pcm.is_empty() {
        return Err("empty audio".to_string());
    }
    // Fixed-language mode (autoLang = false) recognizes Persian, Nava's primary language.
    let lang: &str = if auto_lang {
        detect_language(asr, pcm).unwrap_or("fa")
    } else {
        "fa"
    };

    let models: &tinyasr::Models = if lang == "tr" {
        asr.tr
            .as_ref()
            .ok_or_else(|| "Turkish speech model is not loaded".to_string())?
    } else {
        asr.en_fa
            .as_ref()
            .ok_or_else(|| "Speech models are not loaded".to_string())?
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

    Ok((out.trim().to_string(), lang.to_string()))
}

// ---------------------------------------------------------------------------
// Translation (tinytranslate)
// ---------------------------------------------------------------------------

fn supported_lang(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" | "english" => Some("en"),
        "fa" | "persian" | "farsi" => Some("fa"),
        "tr" | "turkish" => Some("tr"),
        _ => None,
    }
}

fn load_translator(
    st: &mut TranslatorState,
    src: &'static str,
    tgt: &'static str,
) -> Result<Arc<Translator>, String> {
    let key = (src.to_string(), tgt.to_string());
    if let Some(t) = st.pairs.get(&key) {
        return Ok(t.clone());
    }

    let dir = st.dir.clone();
    if st.core.is_none() {
        let core = SharedCore::from_file(dir.join("core.ttpack"))
            .map_err(|e| format!("translation core load: {e}"))?;
        st.core = Some(Arc::new(core));
    }
    let core = match st.core.clone() {
        Some(c) => c,
        None => return Err("translation core is unavailable".to_string()),
    };

    let mut tr = Translator::load_with_core(
        core,
        dir.join(format!("{src}.ttpack")),
        dir.join(format!("{src}_in.ttpack")),
        dir.join(format!("{tgt}.ttpack")),
        dir.join(format!("{tgt}_out.ttpack")),
    )
    .map_err(|e| format!("translation pair load: {e}"))?;
    tr.set_threads(threads());

    let tr = Arc::new(tr);
    st.pairs.insert(key, tr.clone());
    Ok(tr)
}

fn translate_pair(
    st: &mut TranslatorState,
    text: &str,
    src_raw: &str,
    tgt_raw: &str,
    fast_live: bool,
) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty text".to_string());
    }
    let src = supported_lang(src_raw)
        .ok_or_else(|| format!("unsupported source language: {src_raw}"))?;
    let tgt = supported_lang(tgt_raw)
        .ok_or_else(|| format!("unsupported target language: {tgt_raw}"))?;
    if src == tgt {
        return Ok(text.to_string());
    }

    let tr = load_translator(st, src, tgt)?;
    let opt = TranslateOptions {
        is_html: false,
        beam: if fast_live { 1 } else { 2 },
        ..Default::default()
    };
    let out = tr.translate_with_options(text, opt);
    let out = out.trim().to_string();
    if out.is_empty() {
        return Err("empty translation result".to_string());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// JNI exports — class com.nava.app.NativeBridge
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_nativeVersion<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let v = format!(
        "nava-core {} (tinyasr {}, tinytranslate {})",
        CORE_VERSION,
        tinyasr::version(),
        tinytranslate::version()
    );
    to_jstring(&env, &v)
}

/// Load the en/fa speech recognizer, Silero VAD and tinylid from `models_dir`.
/// Returns "" on success or a human-readable error message.
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_initAsr<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    models_dir: JString<'local>,
) -> jstring {
    let dir = match read_jstring(&mut env, &models_dir) {
        Some(s) => s,
        None => return to_jstring(&env, "invalid models directory argument"),
    };
    let mut g = core();
    g.last_error.clear();
    match load_asr(&mut g.asr, Path::new(&dir)) {
        Ok(()) => to_jstring(&env, ""),
        Err(e) => {
            g.last_error = e.clone();
            to_jstring(&env, &e)
        }
    }
}

/// Load `tr-az.tzf` lazily. Returns "" on success or an error message.
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_loadTurkish<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    models_dir: JString<'local>,
) -> jstring {
    let dir = match read_jstring(&mut env, &models_dir) {
        Some(s) => s,
        None => return to_jstring(&env, "invalid models directory argument"),
    };
    let mut g = core();
    g.last_error.clear();
    match load_turkish(&mut g.asr, Path::new(&dir)) {
        Ok(()) => to_jstring(&env, ""),
        Err(e) => {
            g.last_error = e.clone();
            to_jstring(&env, &e)
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_asrReady<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jboolean {
    let g = core();
    bool_to_jboolean(g.asr.en_fa.is_some())
}

#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_hasTurkish<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jboolean {
    let g = core();
    bool_to_jboolean(g.asr.tr.is_some())
}

/// Point the translator at `tr_dir` (contains core.ttpack + `<lang>.ttpack` + `<lang>_in/out.ttpack`).
/// Returns "" on success or an error message.
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_initTranslator<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    tr_dir: JString<'local>,
) -> jstring {
    let dir = match read_jstring(&mut env, &tr_dir) {
        Some(s) => s,
        None => return to_jstring(&env, "invalid translator directory argument"),
    };
    let path = Path::new(&dir);
    let mut g = core();
    g.last_error.clear();

    if let Some(st) = g.tr.as_ref() {
        if st.dir == path && st.core.is_some() {
            return to_jstring(&env, "");
        }
    }
    if !path.join("core.ttpack").is_file() {
        let msg = "core.ttpack is missing — download the translation packs first";
        g.last_error = msg.to_string();
        return to_jstring(&env, msg);
    }
    g.tr = Some(TranslatorState {
        dir: path.to_path_buf(),
        core: None,
        pairs: HashMap::new(),
    });
    to_jstring(&env, "")
}

/// Pre-load one translation direction (warms the caches). Returns "" or an error message.
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_preloadTranslator<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    src_lang: JString<'local>,
    dst_lang: JString<'local>,
) -> jstring {
    let (Some(src), Some(dst)) = (
        read_jstring(&mut env, &src_lang),
        read_jstring(&mut env, &dst_lang),
    ) else {
        return to_jstring(&env, "invalid language argument");
    };
    let mut g = core();
    g.last_error.clear();
    let res: Result<(), String> = match g.tr.as_mut() {
        Some(st) => match (supported_lang(&src), supported_lang(&dst)) {
            (Some(s), Some(t)) if s != t => load_translator(st, s, t).map(|_| ()),
            (Some(s), Some(t)) if s == t => Ok(()),
            _ => Err(format!("unsupported language pair: {src} -> {dst}")),
        },
        None => Err("translator is not initialized".to_string()),
    };
    match res {
        Ok(()) => to_jstring(&env, ""),
        Err(e) => {
            g.last_error = e.clone();
            to_jstring(&env, &e)
        }
    }
}

/// Translate `text` from `src_lang` to `dst_lang` with the local tinytranslate engine.
/// `fast_live = true` → greedy decode (beam 1) for live subtitles; false → beam 2.
/// Returns null on failure (`lastError()` describes it); returns the text unchanged when src == dst.
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_translateText<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
    src_lang: JString<'local>,
    dst_lang: JString<'local>,
    fast_live: jboolean,
) -> jstring {
    let (Some(text), Some(src), Some(dst)) = (
        read_jstring(&mut env, &text),
        read_jstring(&mut env, &src_lang),
        read_jstring(&mut env, &dst_lang),
    ) else {
        return std::ptr::null_mut();
    };
    let mut g = core();
    g.last_error.clear();
    let res: Result<String, String> = match g.tr.as_mut() {
        Some(st) => translate_pair(st, &text, &src, &dst, fast_live != 0),
        None => Err("translator is not initialized".to_string()),
    };
    match res {
        Ok(out) => to_jstring(&env, &out),
        Err(e) => {
            g.last_error = e;
            std::ptr::null_mut()
        }
    }
}

/// Transcribe 16 kHz mono float PCM. `auto_lang = true` detects en/fa(/tr) with tinylid.
/// Returns JSON `{"lang":"en","text":"…","samples":N}` or null on failure (`lastError()`).
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_transcribeAudio<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    pcm: JFloatArray<'local>,
    auto_lang: jboolean,
) -> jstring {
    let len = match env.get_array_length(&pcm) {
        Ok(n) if n > 0 => n as usize,
        _ => {
            let mut g = core();
            g.last_error = "empty audio".to_string();
            return std::ptr::null_mut();
        }
    };
    let mut buf = vec![0f32; len];
    if env.get_float_array_region(&pcm, 0, &mut buf).is_err() {
        let mut g = core();
        g.last_error = "could not read audio samples".to_string();
        return std::ptr::null_mut();
    }

    let mut g = core();
    g.last_error.clear();
    match transcribe_pcm(&g.asr, &buf, auto_lang != 0) {
        Ok((text, lang)) => {
            let json = format!(
                "{{\"lang\":\"{}\",\"text\":\"{}\",\"samples\":{}}}",
                json_escape(&lang),
                json_escape(&text),
                len
            );
            to_jstring(&env, &json)
        }
        Err(e) => {
            g.last_error = e;
            std::ptr::null_mut()
        }
    }
}

/// Human-readable message of the last failure ("" when the last call succeeded).
#[no_mangle]
pub extern "system" fn Java_com_nava_app_NativeBridge_lastError<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let g = core();
    let e = g.last_error.clone();
    to_jstring(&env, &e)
}
