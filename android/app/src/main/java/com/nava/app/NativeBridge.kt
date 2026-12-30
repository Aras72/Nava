package com.nava.app

import org.json.JSONObject

/**
 * JNI bridge to the Rust core (`libnava_core.so`, crate `android/nava-core`).
 * Every method name maps 1:1 to a `Java_com_nava_app_NativeBridge_<name>` export.
 */
object NativeBridge {
    init {
        System.loadLibrary("nava_core")
    }

    /** e.g. "nava-core 1.0.0 (tinyasr 10, tinytranslate 3)". */
    @JvmStatic
    external fun nativeVersion(): String

    /** Load en-fa recognizer + Silero VAD + tinylid from `modelsDir`. Returns "" or an error message. */
    @JvmStatic
    external fun initAsr(modelsDir: String): String

    /** Lazily load tr-az.tzf from `modelsDir`. Returns "" or an error message. */
    @JvmStatic
    external fun loadTurkish(modelsDir: String): String

    @JvmStatic
    external fun asrReady(): Boolean

    @JvmStatic
    external fun hasTurkish(): Boolean

    /** Point the translator at `trDir` (core.ttpack + <lang> packs). Returns "" or an error message. */
    @JvmStatic
    external fun initTranslator(trDir: String): String

    /** Pre-load one direction (warms the caches). Returns "" or an error message. */
    @JvmStatic
    external fun preloadTranslator(srcLang: String, dstLang: String): String

    /**
     * Translate with the local tinytranslate engine.
     * `fastLive = true` → greedy decode (beam 1) for live subtitles; false → beam 2.
     * Returns null on failure ([lastError] describes it). Same-language calls return the text as is.
     */
    @JvmStatic
    external fun translateText(text: String, srcLang: String, dstLang: String, fastLive: Boolean): String?

    /**
     * Transcribe 16 kHz mono float PCM. `autoLang = true` lets tinylid pick en/fa/tr.
     * Returns JSON `{"lang":"en","text":"...","samples":N}` or null on failure.
     */
    @JvmStatic
    external fun transcribeAudio(pcm16k: FloatArray, autoLang: Boolean): String?

    /** Human-readable message of the last failure ("" when the last call succeeded). */
    @JvmStatic
    external fun lastError(): String

    data class SpeechResult(val lang: String, val text: String)

    /** Parse the JSON returned by [transcribeAudio]. */
    @JvmStatic
    fun parseSpeech(json: String?): SpeechResult? {
        if (json == null) return null
        return try {
            val o = JSONObject(json)
            SpeechResult(o.optString("lang", "fa"), o.optString("text", ""))
        } catch (e: Exception) {
            null
        }
    }
}
