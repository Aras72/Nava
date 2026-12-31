package com.nava.tv

import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong

class TranslationException(message: String) : Exception(message)

/**
 * Online translation chain for Nava TV (no local tinytranslate engine — keeps the TV APK tiny):
 *   0. Gemini (optional, only when the user saved a key) — batch and single-line, with cooldown
 *   1. Google gtx        translate.googleapis.com
 *   2. Google dict       clients5.google.com
 *   3. MyMemory          api.mymemory.translated.net
 *   4. Lingva            lingva.ml + public mirrors
 *
 * The provider that answered last is tried first on the next call (same behaviour as the
 * desktop chain). All network calls go through [Net], so the optional proxy applies.
 */
object OnlineTranslator {
    const val GEMINI_MODEL = "gemini-3.5-flash-lite"
    private const val UA = "NavaTV/1.0.0"
    private const val UA_BROWSER =
        "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

    private const val PROVIDER_GOOGLE = 0
    private const val PROVIDER_DICT = 1
    private const val PROVIDER_MYMEMORY = 2
    private const val PROVIDER_LINGVA = 3
    private const val PROVIDER_COUNT = 4

    private const val GEN_QUOTA_SECS = 60L
    private const val GEN_AUTH_SECS = 180L
    private const val GEN_TRANSIENT_SECS = 20L

    data class Result(val text: String, val provider: String)

    @Volatile
    private var preferred: Int = PROVIDER_GOOGLE
    private val geminiCooldownUntil = AtomicLong(0L)

    fun resetState() {
        preferred = PROVIDER_GOOGLE
        geminiCooldownUntil.set(0L)
    }

    fun setGeminiKeyChanged() {
        geminiCooldownUntil.set(0L)
    }

    private fun nowSec(): Long = System.currentTimeMillis() / 1000L

    fun geminiAvailable(key: String): Boolean =
        key.trim().isNotEmpty() && nowSec() >= geminiCooldownUntil.get()

    fun normalizeLang(code: String): String? =
        YouTubeCaptions.normalizeLang(code)

    fun langName(code: String?): String = when (code?.trim()?.lowercase(Locale.US)) {
        "fa" -> "Persian (Farsi)"
        "en" -> "English"
        "tr" -> "Turkish"
        else -> "the source language"
    }

    // -----------------------------------------------------------------------
    // Single-line translation through the free chain
    // -----------------------------------------------------------------------

    private data class Attempt(val result: Result?, val error: String?)

    fun translate(text: String, srcLang: String, targetLang: String): Result {
        val t = text.trim()
        if (t.isEmpty()) throw TranslationException("empty text")
        val target = targetLang.trim().lowercase(Locale.US)
        if (target.isEmpty()) throw TranslationException("missing target language")
        val src = normalizeLang(srcLang) ?: "auto"
        val q = Net.urlEncode(t)
        val errors = ArrayList<String>()
        val start = preferred
        for (step in 0 until PROVIDER_COUNT) {
            val idx = (start + step) % PROVIDER_COUNT
            val a = tryProvider(idx, target, q, src)
            val r = a.result
            if (r != null) {
                preferred = idx
                return r
            }
            if (!a.error.isNullOrEmpty()) errors.add(a.error)
        }
        throw TranslationException(if (errors.isEmpty()) "No translation provider available" else errors.joinToString(" | "))
    }

    private fun httpGet(url: String, connectMs: Int = 3500, readMs: Int = 4500): Net.Response =
        Net.request(
            url, "GET",
            mapOf(
                "User-Agent" to UA_BROWSER,
                "Accept" to "*/*",
                "Accept-Language" to "en-US,en;q=0.9"
            ),
            null, connectMs, readMs, 512 * 1024
        )

    private fun tryProvider(idx: Int, target: String, q: String, src: String): Attempt {
        return when (idx) {
            PROVIDER_GOOGLE -> {
                try {
                    val url = "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=$target&dt=t&q=$q"
                    val r = httpGet(url)
                    if (r.code != 200) return Attempt(null, "Google: HTTP ${r.code}")
                    val out = parseGtx(r.text) ?: return Attempt(null, "Google: unexpected response")
                    Attempt(Result(out, "Google"), null)
                } catch (t: Throwable) {
                    Attempt(null, "Google: ${t.message ?: t.javaClass.simpleName}")
                }
            }
            PROVIDER_DICT -> {
                try {
                    val url = "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl=$target&q=$q"
                    val r = httpGet(url)
                    if (r.code != 200) return Attempt(null, "Google dict: HTTP ${r.code}")
                    val out = parseDict(r.text) ?: return Attempt(null, "Google dict: unexpected response")
                    Attempt(Result(out, "Google dict"), null)
                } catch (t: Throwable) {
                    Attempt(null, "Google dict: ${t.message ?: t.javaClass.simpleName}")
                }
            }
            PROVIDER_MYMEMORY -> {
                val mmSrc = if (src == "auto") "autodetect" else src
                if (mmSrc == target) return Attempt(null, null)
                try {
                    val url = "https://api.mymemory.translated.net/get?q=$q&langpair=${Net.urlEncode("$mmSrc|$target")}"
                    val r = httpGet(url)
                    if (r.code != 200) return Attempt(null, "MyMemory: HTTP ${r.code}")
                    val out = parseMyMemory(r.text) ?: return Attempt(null, "MyMemory: unexpected response")
                    Attempt(Result(out, "MyMemory"), null)
                } catch (t: Throwable) {
                    Attempt(null, "MyMemory: ${t.message ?: t.javaClass.simpleName}")
                }
            }
            PROVIDER_LINGVA -> {
                val lvSrc = if (src == "auto") "auto" else src
                if (lvSrc == target) return Attempt(null, null)
                var lastErr = "Lingva: no mirror answered"
                for ((host, label) in listOf(
                    "lingva.ml" to "Lingva",
                    "lingva.garudalinux.org" to "Lingva (mirror)",
                    "translate.plausibility.cloud" to "Lingva (mirror)"
                )) {
                    try {
                        val url = "https://$host/api/v1/$lvSrc/$target/$q"
                        val r = httpGet(url)
                        if (r.code == 200) {
                            val out = parseLingva(r.text)
                            if (out != null) return Attempt(Result(out, label), null)
                            lastErr = "$label: unexpected response"
                        } else {
                            lastErr = "$label: HTTP ${r.code}"
                        }
                    } catch (t: Throwable) {
                        lastErr = "$label: ${t.message ?: t.javaClass.simpleName}"
                    }
                }
                Attempt(null, lastErr)
            }
            else -> Attempt(null, null)
        }
    }

    // -----------------------------------------------------------------------
    // Optional Gemini (single line + batch for subtitles)
    // -----------------------------------------------------------------------

    private fun markGeminiCooldown(secs: Long) {
        if (secs > 0) geminiCooldownUntil.set(nowSec() + secs)
    }

    private fun geminiEndpoint(key: String): String =
        "https://generativelanguage.googleapis.com/v1beta/models/$GEMINI_MODEL:generateContent?key=${Net.urlEncode(key.trim())}"

    private fun geminiPost(body: JSONObject, key: String, connectMs: Int, readMs: Int): Net.Response =
        Net.request(
            geminiEndpoint(key), "POST",
            mapOf(
                "User-Agent" to UA,
                "Content-Type" to "application/json",
                "Accept" to "application/json"
            ),
            body.toString().toByteArray(Charsets.UTF_8), connectMs, readMs, 512 * 1024
        )

    private fun geminiErrorCooldown(code: Int): Long = when {
        code == 429 -> GEN_QUOTA_SECS
        code == 400 || code == 401 || code == 403 || code == 404 -> GEN_AUTH_SECS
        code >= 500 -> GEN_TRANSIENT_SECS
        else -> 0L
    }

    /** Single-line Gemini translation, or null on failure (cooldown is set when appropriate). */
    fun geminiTranslate(text: String, srcLang: String, targetLang: String, key: String): Result? {
        if (!geminiAvailable(key)) return null
        val target = targetLang.trim().lowercase(Locale.US)
        val src = normalizeLang(srcLang)
        return try {
            val body = buildGeminiBody(text, src, target)
            val r = geminiPost(body, key, 3500, 5000)
            if (r.code != 200) {
                markGeminiCooldown(geminiErrorCooldown(r.code))
                return null
            }
            val out = parseGemini(r.text)
            if (out == null) return null // unusable 200 reply — no cooldown (same as desktop)
            Result(out, "Gemini")
        } catch (_: Throwable) {
            markGeminiCooldown(GEN_TRANSIENT_SECS)
            null
        }
    }

    /**
     * Batch Gemini translation for subtitle lines: one request for up to ~20 lines, expecting a
     * JSON array of exactly [lines].size translated strings. Returns null on any failure so the
     * caller can fall back to the free chain (a bad key / quota starts a cooldown).
     */
    fun geminiBatch(lines: List<String>, srcLang: String?, targetLang: String, key: String): List<String>? {
        if (lines.isEmpty()) return emptyList()
        if (!geminiAvailable(key)) return null
        val target = targetLang.trim().lowercase(Locale.US)
        val src = if (srcLang == null) null else normalizeLang(srcLang)
        return try {
            val body = buildGeminiBatchBody(lines, src, target)
            val r = geminiPost(body, key, 5000, 25000)
            if (r.code != 200) {
                markGeminiCooldown(geminiErrorCooldown(r.code))
                return null
            }
            val raw = parseGemini(r.text) ?: return null
            val arr = parseJsonStringArray(raw) ?: return null
            if (arr.size != lines.size) return null
            arr
        } catch (_: Throwable) {
            markGeminiCooldown(GEN_TRANSIENT_SECS)
            null
        }
    }

    fun buildGeminiBatchBody(lines: List<String>, src: String?, target: String): JSONObject {
        val targetName = langName(target)
        val srcName = if (src == null || src == "auto") "the source language" else langName(src)
        val system = "You are a translation engine for YouTube subtitles. Translate every numbered line from $srcName into $targetName. " +
            "Keep the same order and translate ALL ${lines.size} lines; do not merge, split or skip lines. " +
            "Output ONLY a JSON array of exactly ${lines.size} strings (the translations in order) — no explanations, no markdown, no fences, no line numbers, no original text. " +
            "Keep each translation short and natural for on-screen subtitles, matching the speaker's tone; translate slang and idioms naturally. " +
            "If a line is already in $targetName, repeat it unchanged."
        val numbered = lines.mapIndexed { i, s -> "${i + 1}. ${s.trim()}" }.joinToString("\n")
        val user = "Lines:\n$numbered"
        val root = JSONObject()
        root.put("systemInstruction", JSONObject().put("parts", JSONArray().put(JSONObject().put("text", system))))
        root.put(
            "contents",
            JSONArray().put(
                JSONObject().put("role", "user")
                    .put("parts", JSONArray().put(JSONObject().put("text", user)))
            )
        )
        return root
    }

    // -----------------------------------------------------------------------
    // Pure builders / parsers (unit-tested)
    // -----------------------------------------------------------------------

    fun buildGeminiBody(text: String, src: String?, target: String): JSONObject {
        val targetName = langName(target)
        val srcName = if (src == null || src == "auto") "the source language" else langName(src)
        val system = "You are a translation engine for YouTube subtitles. Translate the user's line from $srcName into $targetName. " +
            "Output ONLY the natural, idiomatic, spoken-style translation: no quotes, no explanations, no markdown, no notes, no transliteration, no original text. " +
            "Match the tone and register of the speaker, and make slang and idioms sound native. " +
            "If the line is already in $targetName, repeat it unchanged. Translate only the line after 'Line:'."
        val user = "Line: ${text.trim()}"
        val root = JSONObject()
        root.put("systemInstruction", JSONObject().put("parts", JSONArray().put(JSONObject().put("text", system))))
        root.put(
            "contents",
            JSONArray().put(
                JSONObject().put("role", "user")
                    .put("parts", JSONArray().put(JSONObject().put("text", user)))
            )
        )
        return root
    }

    /** `[[["translated chunk","source",...], ...], ...]` → concatenated translated chunks. */
    fun parseGtx(body: String): String? {
        return try {
            val outer = JSONArray(body)
            val chunks = outer.optJSONArray(0) ?: return null
            val sb = StringBuilder()
            for (i in 0 until chunks.length()) {
                val part = chunks.optJSONArray(i) ?: continue
                if (!part.isNull(0)) sb.append(part.optString(0, ""))
            }
            sb.toString().trim().ifEmpty { null }
        } catch (_: Throwable) {
            null
        }
    }

    /** Google dict fallback: `[["translated","detected"], ...]` pairs or a flat `["translated", ...]`. */
    fun parseDict(body: String): String? {
        return try {
            val outer = JSONArray(body)
            val sb = StringBuilder()
            for (i in 0 until outer.length()) {
                when (val item = outer.opt(i)) {
                    is JSONArray -> sb.append(item.optString(0, ""))
                    is String -> sb.append(item)
                }
            }
            sb.toString().trim().ifEmpty { null }
        } catch (_: Throwable) {
            null
        }
    }

    /** MyMemory: rejects quota / language-pair warnings and non-200 responseStatus. */
    fun parseMyMemory(body: String): String? {
        return try {
            val j = JSONObject(body)
            val st = j.opt("responseStatus")
            val ok = when (st) {
                is Number -> Math.abs(st.toDouble() - 200.0) < 0.5
                is String -> st.trim() == "200"
                else -> true
            }
            if (!ok) return null
            val t = j.optJSONObject("responseData")?.optString("translatedText", "") ?: return null
            val up = t.uppercase(Locale.US)
            if (up.contains("MYMEMORY WARNING") || up.contains("PLEASE SELECT TWO DISTINCT") || up.contains("QUERY LENGTH LIMIT")) return null
            t.trim().ifEmpty { null }
        } catch (_: Throwable) {
            null
        }
    }

    /** Lingva: `{"translation":"…"}` or `{"error":"…"}`. */
    fun parseLingva(body: String): String? {
        return try {
            val j = JSONObject(body)
            if (j.has("error")) return null
            j.optString("translation", "").trim().ifEmpty { null }
        } catch (_: Throwable) {
            null
        }
    }

    /** Gemini generateContent: skips `thought` parts; rejects `{"error":…}` payloads. */
    fun parseGemini(body: String): String? {
        return try {
            val j = JSONObject(body)
            if (j.has("error")) return null
            val cands = j.optJSONArray("candidates") ?: return null
            if (cands.length() == 0) return null
            val parts = cands.optJSONObject(0)?.optJSONObject("content")?.optJSONArray("parts") ?: return null
            val sb = StringBuilder()
            for (i in 0 until parts.length()) {
                val p = parts.optJSONObject(i) ?: continue
                if (p.optBoolean("thought", false)) continue
                sb.append(p.optString("text", ""))
            }
            cleanGeminiOutput(sb.toString()).ifEmpty { null }
        } catch (_: Throwable) {
            null
        }
    }

    /** Strips code fences and surrounding quotes the model was told not to add anyway. */
    fun cleanGeminiOutput(raw: String): String {
        var s = raw.trim()
        if (s.startsWith("```")) {
            val rest = s.substring(3)
            val nl = rest.indexOf('\n')
            val body = if (nl >= 0) rest.substring(nl + 1) else ""
            s = body.trimEnd().removeSuffix("```").trim()
        }
        val pairs = listOf(Pair("\"", "\""), Pair("«", "»"), Pair("“", "”"))
        for ((open, close) in pairs) {
            if (s.startsWith(open) && s.endsWith(close) && s.length > open.length + close.length) {
                val inner = s.substring(open.length, s.length - close.length).trim()
                if (inner.isNotEmpty() && !inner.contains(open)) s = inner
            }
        }
        return s.trim()
    }

    /** Parses a JSON string array from model output (tolerates fences and leading/trailing prose). */
    fun parseJsonStringArray(raw: String): List<String>? {
        val s = raw.trim()
        val start = s.indexOf('[')
        val end = s.lastIndexOf(']')
        if (start < 0 || end <= start) return null
        return try {
            val arr = JSONArray(s.substring(start, end + 1))
            val out = ArrayList<String>(arr.length())
            for (i in 0 until arr.length()) {
                val v = arr.opt(i)
                if (v !is String) return null
                out.add(v.trim())
            }
            out
        } catch (_: Throwable) {
            null
        }
    }
}
