package com.nava.app

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URL
import java.util.Locale

/**
 * YouTube caption extractor + sentence merger + SRT/HTML builders (all offline, pure Kotlin).
 *
 * Flow (no external yt-dlp, no browser extension):
 *  1. [extractVideoId] accepts every common YouTube link shape (watch?v=, youtu.be/, /shorts/,
 *     /live/, /embed/, m.youtube.com/, or a raw 11-character id).
 *  2. [fetch] asks YouTube's own player endpoint for the caption tracks (ANDROID innertube client
 *     → WEB client → watch page `ytInitialPlayerResponse`). If the video already has captions in
 *     the chosen Translate-To language they are used directly (zero translation); otherwise a
 *     manual English track, then auto English, then any manual track, then the first track is
 *     chosen. The track is fetched as json3 (XML fallback), entities are decoded and tiny 1–2 s
 *     rolling fragments are merged into readable ~1.8–6 s sentences without overlap.
 *  3. [buildPlayerHtml] generates the synced player page served from a tiny localhost HTTP server
 *     (YouTube's IFrame API rejects file:// origins with Error 153). The Android WebView hides the
 *     HTML pill and forwards the active cue to the native Vazirmatn overlay via `NavaBridge`.
 */
object YouTubeCaptions {
    const val UA_WEB =
        "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
    private const val UA_ANDROID = "com.google.android.youtube/20.10.38 (Linux; U; Android 11) gzip"
    private const val PLAYER_URL = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false"
    private const val ANDROID_CLIENT_VERSION = "20.10.38"
    private const val WEB_CLIENT_VERSION = "2.20241202.01.00"
    private const val MAX_BODY = 4 * 1024 * 1024

    const val MERGE_MIN_MS = 1800L
    const val MERGE_MAX_MS = 6000L
    const val MERGE_MAX_CHARS = 85
    const val MERGE_MAX_GAP_MS = 1200L
    const val MERGE_TIGHT_GAP_MS = 400L

    data class RawCue(val startMs: Long, val endMs: Long, val text: String)
    data class Cue(val startMs: Long, val endMs: Long, val text: String, val original: String)
    data class Track(val baseUrl: String, val lang: String, val isAuto: Boolean, val name: String)
    data class PlayerInfo(val title: String, val status: String, val reason: String, val tracks: List<Track>)
    data class Fetched(
        val videoId: String,
        val title: String,
        val sourceLang: String,
        val alreadyTarget: Boolean,
        val cues: List<RawCue>
    )

    class CaptionException(message: String) : Exception(message)

    // -----------------------------------------------------------------------
    // URL / video id parsing
    // -----------------------------------------------------------------------

    private fun isValidId(id: String): Boolean =
        id.length == 11 && id.all { it.isLetterOrDigit() && it.code < 128 || it == '-' || it == '_' }

    /** Extract the 11-character video id from any link shape, raw id, or shared text with a link. */
    fun extractVideoId(input: String): String? {
        val s = input.trim()
        if (s.isEmpty()) return null
        if (isValidId(s)) return s
        var start = s.indexOf("https://")
        if (start < 0) start = s.indexOf("http://")
        if (start < 0) start = 0
        val candidate = s.substring(start)
        val url = candidate.split(Regex("\\s+")).firstOrNull().orEmpty()
            .trim('"', '\'', '<', '>', ')', '(', ',', '.')
        val afterScheme = url.substringAfter("://", url)
        val noFrag = afterScheme.substringBefore('#')
        val slash = noFrag.indexOf('/')
        val host = if (slash >= 0) noFrag.substring(0, slash) else noFrag
        val pathQuery = if (slash >= 0) noFrag.substring(slash) else ""
        var h = host.lowercase(Locale.US)
        if (h.startsWith("www.")) h = h.removePrefix("www.")
        if (h.startsWith("m.")) h = h.removePrefix("m.")
        val path = pathQuery.substringBefore('?')
        val query = if (pathQuery.contains('?')) pathQuery.substringAfter('?') else ""
        if (h == "youtu.be") {
            val id = path.trimStart('/').split('/').firstOrNull().orEmpty()
            return if (isValidId(id)) id else null
        }
        if (h != "youtube.com" && h != "music.youtube.com" && h != "youtube-nocookie.com") return null
        if (path == "/watch") {
            for (pair in query.split('&')) {
                val eq = pair.indexOf('=')
                if (eq > 0 && pair.substring(0, eq) == "v") {
                    val id = pair.substring(eq + 1).substringBefore('&')
                    if (isValidId(id)) return id
                }
            }
            return null
        }
        for (prefix in listOf("/shorts/", "/live/", "/embed/", "/v/")) {
            if (path.startsWith(prefix)) {
                val id = path.substring(prefix.length).substringBefore('/')
                if (isValidId(id)) return id
            }
        }
        return null
    }

    /** First clean YouTube URL inside shared text (used by Share → Nava). */
    fun findFirstVideoUrl(text: String): String? {
        val re = Regex("https?://\\S+")
        for (m in re.findAll(text)) {
            val u = m.value.trim('"', '\'', '<', '>', ')', '(', ',', '.')
            if (extractVideoId(u) != null) return u
        }
        return null
    }

    fun normalizeLang(code: String): String? {
        val base = code.trim().lowercase(Locale.US).split('-', '_').firstOrNull().orEmpty()
        return when (base) {
            "en" -> "en"
            "fa" -> "fa"
            "tr" -> "tr"
            else -> null
        }
    }

    // -----------------------------------------------------------------------
    // Entity decoding + text cleaning
    // -----------------------------------------------------------------------

    private fun codePointToString(cp: Int): String? = try {
        String(Character.toChars(cp))
    } catch (_: Exception) {
        null
    }

    fun decodeEntities(s: String): String {
        if (!s.contains('&')) return s
        val sb = StringBuilder(s.length)
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '&') {
                val semi = s.indexOf(';', i + 1)
                if (semi > i && semi - i <= 12) {
                    val ent = s.substring(i + 1, semi)
                    val dec: String? = when (ent) {
                        "amp" -> "&"
                        "lt" -> "<"
                        "gt" -> ">"
                        "quot" -> "\""
                        "apos" -> "'"
                        "nbsp" -> " "
                        else -> when {
                            ent.startsWith("#x") || ent.startsWith("#X") ->
                                ent.substring(2).toIntOrNull(16)?.let { codePointToString(it) }
                            ent.startsWith("#") ->
                                ent.substring(1).toIntOrNull()?.let { codePointToString(it) }
                            else -> null
                        }
                    }
                    if (dec != null) {
                        sb.append(dec)
                        i = semi + 1
                        continue
                    }
                }
            }
            sb.append(c)
            i++
        }
        return sb.toString()
    }

    private fun stripTags(s: String): String {
        if (!s.contains('<')) return s
        val sb = StringBuilder(s.length)
        var inTag = false
        for (c in s) {
            when {
                c == '<' -> inTag = true
                c == '>' -> inTag = false
                !inTag -> sb.append(c)
            }
        }
        return sb.toString()
    }

    fun cleanCaptionText(s: String): String {
        val decoded = decodeEntities(stripTags(s))
        val sb = StringBuilder(decoded.length)
        var lastSpace = true
        for (c in decoded) {
            val ch = when (c) {
                '\n', '\r', '\t', '\u00a0', '\u200b', '\ufeff', '\u3000' -> ' '
                else -> c
            }
            if (ch == ' ') {
                if (!lastSpace) {
                    sb.append(' ')
                    lastSpace = true
                }
            } else {
                sb.append(ch)
                lastSpace = false
            }
        }
        return sb.toString().trim()
    }

    private fun joinText(a: String, b: String): String {
        val x = a.trimEnd()
        val y = b.trimStart()
        if (x.isEmpty()) return y
        if (y.isEmpty()) return x
        val last = x.last()
        val first = y.first()
        val cjk = { c: Char ->
            val v = c.code
            v in 0x3040..0x30FF || v in 0x3400..0x4DBF || v in 0x4E00..0x9FFF || v in 0xAC00..0xD7AF
        }
        return if (cjk(last) || cjk(first)) "$x$y" else "$x $y"
    }

    private fun endsSentence(text: String): Boolean {
        val last = text.trimEnd().lastOrNull() ?: return false
        return last in ".?!…。？！؟"
    }

    // -----------------------------------------------------------------------
    // Player response + track choice
    // -----------------------------------------------------------------------

    fun parsePlayerResponse(text: String): PlayerInfo? {
        return try {
            val j = JSONObject(text)
            val vd = j.optJSONObject("videoDetails")
            val title = vd?.optString("title", "") ?: ""
            val ps = j.optJSONObject("playabilityStatus")
            val status = ps?.optString("status", "") ?: ""
            val reason = ps?.optString("reason", "") ?: ""
            val tracks = ArrayList<Track>()
            val arr = j.optJSONObject("captions")
                ?.optJSONObject("playerCaptionsTracklistRenderer")
                ?.optJSONArray("captionTracks")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val t = arr.optJSONObject(i) ?: continue
                    val base = t.optString("baseUrl", "")
                    val lang = t.optString("languageCode", "")
                    if (base.isEmpty() || lang.isEmpty()) continue
                    val kind = t.optString("kind", "")
                    val vss = t.optString("vssId", "")
                    val isAuto = kind.equals("asr", ignoreCase = true) || vss.startsWith("a.")
                    val nameObj = t.optJSONObject("name")
                    var name = nameObj?.optString("simpleText", "") ?: ""
                    if (name.isEmpty()) {
                        val runs = nameObj?.optJSONArray("runs")
                        if (runs != null && runs.length() > 0) {
                            name = runs.optJSONObject(0)?.optString("text", "") ?: ""
                        }
                    }
                    tracks.add(Track(base, lang, isAuto, name))
                }
            }
            PlayerInfo(title, status, reason, tracks)
        } catch (_: Exception) {
            null
        }
    }

    private fun langMatches(lang: String, target: String): Boolean {
        val l = lang.lowercase(Locale.US)
        val t = target.lowercase(Locale.US)
        return l == t || l.startsWith("$t-") || l.startsWith("${t}_")
    }

    /**
     * Pick the caption track for `target` (fa/en/tr): returns (index, alreadyInTargetLanguage).
     * Target-language track (manual over auto) → direct zero-translate; otherwise manual English,
     * auto English, any manual track, then the first available track.
     */
    fun pickTrack(tracks: List<Track>, target: String): Pair<Int, Boolean>? {
        if (tracks.isEmpty()) return null
        val t = target.trim().lowercase(Locale.US)
        tracks.indexOfFirst { langMatches(it.lang, t) && !it.isAuto }.let { if (it >= 0) return Pair(it, true) }
        tracks.indexOfFirst { langMatches(it.lang, t) }.let { if (it >= 0) return Pair(it, true) }
        tracks.indexOfFirst { langMatches(it.lang, "en") && !it.isAuto }.let { if (it >= 0) return Pair(it, false) }
        tracks.indexOfFirst { langMatches(it.lang, "en") }.let { if (it >= 0) return Pair(it, false) }
        tracks.indexOfFirst { !it.isAuto }.let { if (it >= 0) return Pair(it, false) }
        return Pair(0, false)
    }

    /** Balanced-brace slice of `ytInitialPlayerResponse` inside a watch-page HTML document. */
    fun extractYtInitialPlayerResponse(html: String): String? {
        val marker = "ytInitialPlayerResponse"
        var from = 0
        while (true) {
            val pos = html.indexOf(marker, from)
            if (pos < 0) return null
            val afterStart = pos + marker.length
            var brace = -1
            var i = afterStart
            val limit = minOf(html.length, afterStart + 64)
            while (i < limit) {
                val ch = html[i]
                if (ch == '{') {
                    brace = i
                    break
                }
                if (ch != ':' && ch != '=' && ch != ' ' && ch != '\n' && ch != '\r' && ch != '\t' && ch != '"') break
                i++
            }
            if (brace >= 0) {
                val end = findMatchingBrace(html, brace)
                if (end > brace) return html.substring(brace, end + 1)
            }
            from = afterStart
        }
    }

    private fun findMatchingBrace(s: String, start: Int): Int {
        if (start >= s.length || s[start] != '{') return -1
        var depth = 0
        var inStr = false
        var esc = false
        var i = start
        while (i < s.length) {
            val c = s[i]
            if (inStr) {
                if (esc) esc = false
                else if (c == '\\') esc = true
                else if (c == '"') inStr = false
            } else {
                when (c) {
                    '"' -> inStr = true
                    '{' -> depth++
                    '}' -> {
                        depth--
                        if (depth == 0) return i
                    }
                }
            }
            i++
        }
        return -1
    }

    // -----------------------------------------------------------------------
    // Caption body parsing (json3 + XML) and smart sentence merging
    // -----------------------------------------------------------------------

    fun parseJson3(body: String): List<RawCue> {
        val out = ArrayList<RawCue>()
        try {
            val root = JSONObject(body)
            val events = root.optJSONArray("events") ?: return emptyList()
            for (i in 0 until events.length()) {
                val ev = events.optJSONObject(i) ?: continue
                val start = ev.optLong("tStartMs", 0L)
                val dur = ev.optLong("dDurationMs", 0L)
                val sb = StringBuilder()
                val segs = ev.optJSONArray("segs")
                if (segs != null) {
                    for (k in 0 until segs.length()) {
                        sb.append(segs.optJSONObject(k)?.optString("utf8", "") ?: "")
                    }
                } else {
                    sb.append(ev.optString("utf8", ""))
                }
                val text = cleanCaptionText(sb.toString())
                if (text.isEmpty()) continue
                var end = start + dur
                if (end <= start) end = start + 1500
                out.add(RawCue(start, end, text))
            }
        } catch (_: Exception) {
            return emptyList()
        }
        out.sortBy { it.startMs }
        return out
    }

    private val TEXT_TAG = Regex("<text\\b([^>]*)>(.*?)</text>", RegexOption.DOT_MATCHES_ALL)
    private val P_TAG = Regex("<p\\s([^>]*)>(.*?)</p>", RegexOption.DOT_MATCHES_ALL)

    private fun attr(attrs: String, name: String): String? {
        val re = Regex("(?:^|\\s)" + Regex.escape(name) + "=\"([^\"]*)\"")
        return re.find(attrs)?.groupValues?.getOrNull(1)
    }

    fun parseXml(body: String): List<RawCue> {
        val out = ArrayList<RawCue>()
        for (m in TEXT_TAG.findAll(body)) {
            val attrs = m.groupValues[1]
            val text = cleanCaptionText(m.groupValues[2])
            if (text.isEmpty()) continue
            val start = attr(attrs, "start")?.toDoubleOrNull() ?: 0.0
            val dur = attr(attrs, "dur")?.toDoubleOrNull() ?: 2.0
            val sm = Math.round(start * 1000.0)
            var em = Math.round((start + dur) * 1000.0)
            if (em <= sm) em = sm + 1500
            out.add(RawCue(sm, em, text))
        }
        if (out.isNotEmpty()) {
            out.sortBy { it.startMs }
            return out
        }
        // srv3: <p t="ms" d="ms">…<s>…</s>…</p>
        for (m in P_TAG.findAll(body)) {
            val attrs = m.groupValues[1]
            val text = cleanCaptionText(m.groupValues[2])
            if (text.isEmpty()) continue
            val t = attr(attrs, "t")?.toDoubleOrNull() ?: 0.0
            val d = attr(attrs, "d")?.toDoubleOrNull() ?: 1500.0
            val sm = Math.round(t)
            var em = Math.round(t + d)
            if (em <= sm) em = sm + 1500
            out.add(RawCue(sm, em, text))
        }
        out.sortBy { it.startMs }
        return out
    }

    fun parseCaptionsBody(body: String): List<RawCue> {
        val t = body.trimStart('\ufeff', ' ', '\n', '\r', '\t')
        return when {
            t.isEmpty() -> emptyList()
            t.startsWith("{") -> parseJson3(t)
            t.startsWith("<") -> parseXml(t)
            else -> emptyList()
        }
    }

    /**
     * Merge short adjacent fragments into readable subtitle lines: merge when the previous line is
     * under ~1.8 s (or the gap is under 400 ms), never past 6.0 s or ~85 characters, break on
     * sentence-ending punctuation, never bridge a gap longer than 1.2 s and never overlap.
     */
    fun mergeCues(raw: List<RawCue>): List<Cue> {
        val out = ArrayList<Cue>()
        for (c in raw) {
            val text = c.text.trim()
            if (text.isEmpty()) continue
            val cStart = c.startMs.coerceAtLeast(0)
            var cEnd = c.endMs
            if (cEnd <= cStart) cEnd = cStart + 1500
            val last = out.lastOrNull()
            if (last != null) {
                if (cStart < last.startMs) continue
                val gap = cStart - last.endMs
                val lastDur = last.endMs - last.startMs
                val combinedEnd = maxOf(cEnd, last.endMs)
                val combinedDur = combinedEnd - last.startMs
                val combinedLen = last.text.length + 1 + text.length
                val canMerge = gap <= MERGE_MAX_GAP_MS &&
                    combinedDur <= MERGE_MAX_MS &&
                    combinedLen <= MERGE_MAX_CHARS &&
                    !endsSentence(last.text) &&
                    (lastDur < MERGE_MIN_MS || gap <= MERGE_TIGHT_GAP_MS)
                if (canMerge) {
                    val merged = joinText(last.text, text)
                    out[out.size - 1] = Cue(last.startMs, combinedEnd, merged, merged)
                    continue
                }
                if (last.endMs > cStart) {
                    out[out.size - 1] = Cue(last.startMs, maxOf(cStart, last.startMs + 200), last.text, last.original)
                }
            }
            out.add(Cue(cStart, cEnd, text, text))
        }
        for (i in 0 until out.size - 1) {
            val a = out[i]
            val b = out[i + 1]
            if (a.endMs > b.startMs) {
                out[i] = Cue(a.startMs, maxOf(b.startMs, a.startMs + 1), a.text, a.original)
            }
        }
        return out
    }

    // -----------------------------------------------------------------------
    // SRT formatting + escaping
    // -----------------------------------------------------------------------

    fun srtTime(ms: Long): String {
        val v = ms.coerceAtLeast(0)
        val h = v / 3_600_000
        val m = (v / 60_000) % 60
        val s = (v / 1000) % 60
        val milli = v % 1000
        return String.format(Locale.US, "%02d:%02d:%02d,%03d", h, m, s, milli)
    }

    fun formatSrt(cues: List<Cue>): String {
        val sb = StringBuilder()
        for ((i, c) in cues.withIndex()) {
            val end = maxOf(c.endMs, c.startMs + 200)
            sb.append(i + 1).append('\n')
                .append(srtTime(c.startMs)).append(" --> ").append(srtTime(end)).append('\n')
                .append(c.text.replace("\r\n", "\n").trim()).append("\n\n")
        }
        return sb.toString()
    }

    /** JSON string literal safe inside an HTML `<script>` block (escapes < > & and U+2028/2029). */
    fun jsonEscapeJs(s: String): String {
        val sb = StringBuilder(s.length + 2)
        sb.append('"')
        for (c in s) {
            when (c) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                '<' -> sb.append("\\u003c")
                '>' -> sb.append("\\u003e")
                '&' -> sb.append("\\u0026")
                '\u2028' -> sb.append("\\u2028")
                '\u2029' -> sb.append("\\u2029")
                else -> if (c.code < 0x20) sb.append(String.format(Locale.US, "\\u%04x", c.code)) else sb.append(c)
            }
        }
        sb.append('"')
        return sb.toString()
    }

    fun escapeHtml(s: String): String {
        val sb = StringBuilder(s.length)
        for (c in s) {
            when (c) {
                '&' -> sb.append("&amp;")
                '<' -> sb.append("&lt;")
                '>' -> sb.append("&gt;")
                '"' -> sb.append("&quot;")
                '\'' -> sb.append("&#39;")
                else -> sb.append(c)
            }
        }
        return sb.toString()
    }

    // -----------------------------------------------------------------------
    // HTTP (HttpURLConnection with browser-like headers)
    // -----------------------------------------------------------------------

    internal fun http(
        url: String,
        method: String,
        headers: Map<String, String>,
        body: ByteArray?,
        connectMs: Int = 8000,
        readMs: Int = 20000
    ): Pair<Int, ByteArray> {
        val conn = (URL(url).openConnection() as HttpURLConnection)
        try {
            conn.requestMethod = method
            conn.connectTimeout = connectMs
            conn.readTimeout = readMs
            conn.instanceFollowRedirects = true
            conn.useCaches = false
            for ((k, v) in headers) conn.setRequestProperty(k, v)
            if (body != null) {
                conn.doOutput = true
                conn.setFixedLengthStreamingMode(body.size)
                conn.outputStream.use { it.write(body) }
            }
            val code = conn.responseCode
            val stream: InputStream? = if (code in 200..299) conn.inputStream else conn.errorStream
            val bytes = try {
                if (stream != null) readLimited(stream, MAX_BODY) else ByteArray(0)
            } finally {
                try {
                    stream?.close()
                } catch (_: Exception) {
                }
            }
            return Pair(code, bytes)
        } finally {
            try {
                conn.disconnect()
            } catch (_: Exception) {
            }
        }
    }

    private fun readLimited(stream: InputStream, max: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            out.write(buf, 0, n)
            if (out.size() > max) break
        }
        return out.toByteArray()
    }

    private fun fetchPlayerInfo(videoId: String): PlayerInfo {
        val errors = ArrayList<String>()
        var okWithoutCaptions: PlayerInfo? = null

        // 1. ANDROID innertube client
        try {
            val androidBody = ("{\"context\":{\"client\":{\"clientName\":\"ANDROID\",\"clientVersion\":\"$ANDROID_CLIENT_VERSION\","
                + "\"androidSdkVersion\":30,\"hl\":\"en\",\"gl\":\"US\",\"osName\":\"Android\",\"osVersion\":\"11\"}},"
                + "\"videoId\":\"$videoId\",\"contentCheckOk\":true,\"racyCheckOk\":true}")
            val (code, bytes) = http(
                PLAYER_URL, "POST",
                mapOf(
                    "User-Agent" to UA_ANDROID,
                    "Content-Type" to "application/json",
                    "X-YouTube-Client-Name" to "3",
                    "X-YouTube-Client-Version" to ANDROID_CLIENT_VERSION,
                    "Origin" to "https://www.youtube.com"
                ),
                androidBody.toByteArray(Charsets.UTF_8)
            )
            if (code == 200) {
                val info = parsePlayerResponse(String(bytes, Charsets.UTF_8))
                if (info == null) {
                    errors.add("android: unreadable response")
                } else if (info.status == "OK") {
                    if (info.tracks.isNotEmpty()) return info
                    if (okWithoutCaptions == null) okWithoutCaptions = info
                } else {
                    errors.add("android: ${info.status} ${info.reason}")
                }
            } else {
                errors.add("android: HTTP $code")
            }
        } catch (t: Throwable) {
            errors.add("android: ${t.message ?: t.javaClass.simpleName}")
        }

        // 2. WEB innertube client
        try {
            val webBody = ("{\"context\":{\"client\":{\"clientName\":\"WEB\",\"clientVersion\":\"$WEB_CLIENT_VERSION\","
                + "\"hl\":\"en\",\"gl\":\"US\"}},\"videoId\":\"$videoId\"}")
            val (code, bytes) = http(
                PLAYER_URL, "POST",
                mapOf(
                    "User-Agent" to UA_WEB,
                    "Content-Type" to "application/json",
                    "X-YouTube-Client-Name" to "1",
                    "X-YouTube-Client-Version" to WEB_CLIENT_VERSION,
                    "Origin" to "https://www.youtube.com",
                    "Referer" to "https://www.youtube.com/"
                ),
                webBody.toByteArray(Charsets.UTF_8)
            )
            if (code == 200) {
                val info = parsePlayerResponse(String(bytes, Charsets.UTF_8))
                if (info == null) {
                    errors.add("web: unreadable response")
                } else if (info.status == "OK") {
                    if (info.tracks.isNotEmpty()) return info
                    if (okWithoutCaptions == null) okWithoutCaptions = info
                } else {
                    errors.add("web: ${info.status} ${info.reason}")
                }
            } else {
                errors.add("web: HTTP $code")
            }
        } catch (t: Throwable) {
            errors.add("web: ${t.message ?: t.javaClass.simpleName}")
        }

        // 3. Watch page HTML → embedded ytInitialPlayerResponse
        try {
            val watchUrl = "https://www.youtube.com/watch?v=$videoId&hl=en&bpctr=9999999999"
            val (code, bytes) = http(
                watchUrl, "GET",
                mapOf(
                    "User-Agent" to UA_WEB,
                    "Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    "Accept-Language" to "en-US,en;q=0.9"
                ),
                null
            )
            if (code == 200) {
                val html = String(bytes, Charsets.UTF_8)
                val json = extractYtInitialPlayerResponse(html)
                val info = if (json != null) parsePlayerResponse(json) else null
                if (info == null) {
                    errors.add("watch: player response not found")
                } else if (info.status == "OK") {
                    if (info.tracks.isNotEmpty()) return info
                    if (okWithoutCaptions == null) okWithoutCaptions = info
                } else {
                    errors.add("watch: ${info.status} ${info.reason}")
                }
            } else {
                errors.add("watch: HTTP $code")
            }
        } catch (t: Throwable) {
            errors.add("watch: ${t.message ?: t.javaClass.simpleName}")
        }

        okWithoutCaptions?.let { return it }
        val lower = errors.joinToString(" | ").lowercase(Locale.US)
        if (lower.contains("login_required") || lower.contains("not a bot") || lower.contains("sign in")) {
            throw CaptionException("YouTube blocked the caption request (rate-limited / bot check) — try again in a few minutes.")
        }
        if (lower.contains("age") && lower.contains("restrict")) {
            throw CaptionException("This video is age-restricted — captions cannot be fetched.")
        }
        if (lower.contains("unplayable") || (lower.contains("error") && lower.contains("unavailable"))) {
            throw CaptionException("This video is unavailable — check the link.")
        }
        throw CaptionException("Could not fetch captions — ${errors.joinToString(" · ")}")
    }

    private fun fetchCaptionTrack(baseUrl: String): List<RawCue> {
        var url = decodeEntities(baseUrl)
        if (url.startsWith("/")) url = "https://www.youtube.com$url"
        val headers = mapOf(
            "User-Agent" to UA_WEB,
            "Accept" to "*/*",
            "Referer" to "https://www.youtube.com/",
            "Accept-Language" to "en-US,en;q=0.9"
        )
        val json3Url = if (url.contains("fmt=")) url else "$url&fmt=json3"
        var last = ""
        try {
            val (code, bytes) = http(json3Url, "GET", headers, null)
            if (code == 200 && bytes.isNotEmpty()) {
                val cues = parseCaptionsBody(String(bytes, Charsets.UTF_8))
                if (cues.isNotEmpty()) return cues
                last = "caption body was empty"
            } else {
                last = "HTTP $code"
            }
        } catch (t: Throwable) {
            last = t.message ?: t.javaClass.simpleName
        }
        // Fallback: original baseUrl (XML timedtext)
        try {
            val (code, bytes) = http(url, "GET", headers, null)
            if (code == 200 && bytes.isNotEmpty()) {
                val cues = parseCaptionsBody(String(bytes, Charsets.UTF_8))
                if (cues.isNotEmpty()) return cues
            }
        } catch (_: Throwable) {
        }
        throw CaptionException("YouTube returned no caption text ($last)")
    }

    /** Fetch + pick a track + parse/merge captions. Blocking: call from a background thread. */
    fun fetch(videoId: String, target: String): Fetched {
        val info = fetchPlayerInfo(videoId)
        if (info.status != "OK") {
            val reason = info.reason.trim().ifEmpty { info.status }
            throw CaptionException("YouTube says the video is not playable — $reason")
        }
        if (info.tracks.isEmpty()) {
            throw CaptionException("This video has no captions (or the owner disabled them).")
        }
        val (idx, already) = pickTrack(info.tracks, target)
            ?: throw CaptionException("This video has no captions (or the owner disabled them).")
        val track = info.tracks[idx]
        val raw = fetchCaptionTrack(track.baseUrl)
        val merged = mergeCues(raw)
        if (merged.isEmpty()) throw CaptionException("Captions are empty for this video.")
        val title = info.title.trim().ifEmpty { "YouTube · $videoId" }
        val sourceLang = normalizeLang(track.lang) ?: track.lang
        return Fetched(videoId, title, sourceLang, already, merged.map { RawCue(it.startMs, it.endMs, it.text) })
    }

    // -----------------------------------------------------------------------
    // Synced subtitle HTML player (mirrors the Windows page)
    // -----------------------------------------------------------------------

    private const val FONT_CSS_MOBILE =
        "@font-face{font-family:'Vazirmatn';src:url('/font.ttf') format('truetype');font-weight:500;font-display:swap;}"

    private const val PLAYER_TEMPLATE = """<!DOCTYPE html>
<html lang="en" dir="ltr" data-native="__NATIVE_ATTR__">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="referrer" content="strict-origin-when-cross-origin">
<title>Nava — YouTube Subtitles</title>
<style>
__FONT_CSS__
:root{--bone:#F2ECE1;--pill:rgba(11,12,14,.80);--rim:rgba(242,236,225,.20);}
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent;}
html,body{margin:0;height:100%;background:#07080A;color:var(--bone);font-family:'Vazirmatn','Segoe UI',system-ui,-apple-system,sans-serif;overflow:hidden;}
#stage{position:relative;width:100vw;height:100vh;background:#07080A;}
#holder{position:absolute;inset:0;}
#player{position:absolute;inset:0;width:100%;height:100%;}
#player iframe{width:100%;height:100%;}
.topbar{position:absolute;top:0;left:0;right:0;display:flex;align-items:center;gap:8px;padding:10px 12px;z-index:30;background:linear-gradient(180deg,rgba(7,8,10,.86),rgba(7,8,10,0));pointer-events:none;}
.topbar>*{pointer-events:auto;}
.ttl{flex:1;min-width:0;font-size:13px;color:#A8B2C2;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;direction:ltr;text-align:left;}
.ctl{appearance:none;-webkit-appearance:none;border:1px solid var(--rim);background:rgba(17,19,24,.80);color:var(--bone);border-radius:999px;padding:7px 12px;font:600 13px 'Vazirmatn','Segoe UI',sans-serif;cursor:pointer;backdrop-filter:blur(8px);}
.ctl:hover{background:rgba(38,44,58,.92);border-color:rgba(242,236,225,.42);}
.ctl.on{background:#2F6FE4;border-color:#4C8DFF;color:#fff;}
#pill{position:absolute;left:50%;bottom:8.5%;transform:translateX(-50%);max-width:min(88vw,1100px);width:max-content;text-align:center;background:var(--pill);border:1px solid var(--rim);border-radius:14px;padding:10px 20px;backdrop-filter:blur(8px);z-index:20;display:none;box-shadow:0 6px 24px rgba(0,0,0,.45);pointer-events:none;}
#pill .tr{font-size:30px;line-height:1.45;font-weight:500;color:#F2ECE1;letter-spacing:.1px;white-space:pre-wrap;}
#pill .og{display:none;margin-top:4px;font-size:16px;line-height:1.4;color:#B8C0CE;opacity:.92;white-space:pre-wrap;}
#pill.bi .og{display:block;}
#pill.rtl{direction:rtl;unicode-bidi:plaintext;}
#pill.ltr{direction:ltr;}
#loading{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);font-size:14px;color:#8A909C;z-index:15;direction:ltr;}
#notice{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);max-width:min(86vw,560px);background:rgba(17,19,24,.95);border:1px solid rgba(226,199,153,.55);border-radius:16px;padding:18px 22px;text-align:center;z-index:40;display:none;direction:ltr;box-shadow:0 12px 40px rgba(0,0,0,.55);}
#notice.show{display:block;}
#notice h2{margin:0 0 6px;font-size:16px;color:#E2C799;}
#notice p{margin:0;font-size:14px;line-height:1.55;color:#F2ECE1;}
html[data-native="1"] #pill{display:none !important;}
</style>
</head>
<body>
<div id="stage">
<div id="holder"><div id="player"></div></div>
<div class="topbar">
<span class="ttl">__TITLE__</span>
<button class="ctl" id="btnFs" type="button">Fullscreen</button>
__EXTRA_CONTROLS__
</div>
<div id="loading">Loading video…</div>
<div id="notice"><h2 id="nTitle"></h2><p id="nText"></p></div>
<div id="pill" class="ltr"><div class="tr" id="tr"></div><div class="og" id="og"></div></div>
</div>
<script>
var NAVA={videoId:__VIDEO_ID__,target:"__TARGET__",origLang:"__ORIG_LANG__",native:__NATIVE_JS__,rtl:__RTL__,cues:__CUES__};
(function(){
  var cues=NAVA.cues||[];
  var player=null,ready=false,curIdx=-2,showOrig=false,fontPx=30;
  var tr=document.getElementById('tr'),og=document.getElementById('og'),pill=document.getElementById('pill');
  var loading=document.getElementById('loading'),notice=document.getElementById('notice');
  function hasRtl(s){return /[\u0600-\u06FF\u0750-\u077F\uFB50-\uFDFF\uFE70-\uFEFF]/.test(s||'');}
  function findCue(ms){var lo=0,hi=cues.length-1;while(lo<=hi){var mid=(lo+hi)>>1,c=cues[mid];if(ms<c.s)hi=mid-1;else if(ms>=c.e)lo=mid+1;else return mid;}return -1;}
  function showNotice(title,text){if(!notice)return;document.getElementById('nTitle').textContent=title;document.getElementById('nText').textContent=text;notice.className='show';}
  function applyCue(i){if(i===curIdx)return;curIdx=i;var c=i>=0?cues[i]:null;
    if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onCue){NavaBridge.onCue(c?c.t:'',c?c.o:'',c?(NAVA.rtl||hasRtl(c.t)):NAVA.rtl,!!c);}}catch(e){}return;}
    if(!c){pill.style.display='none';return;}
    pill.style.display='block';
    pill.className=(NAVA.rtl||hasRtl(c.t)?'rtl':'ltr')+(showOrig?' bi':'');
    tr.textContent=c.t;og.textContent=c.o||'';
    tr.style.fontSize=fontPx+'px';
  }
  setInterval(function(){if(!ready||!player||!player.getCurrentTime)return;var ms=Math.round(player.getCurrentTime()*1000);applyCue(findCue(ms));},100);
  window.__navaFont=function(d){fontPx=Math.max(16,Math.min(54,fontPx+d));if(!NAVA.native&&curIdx>=0){tr.style.fontSize=fontPx+'px';}};
  window.__navaToggleOrig=function(){showOrig=!showOrig;var b=document.getElementById('btnOrig');if(b){b.className='ctl'+(showOrig?' on':'');}if(!NAVA.native)applyCue(curIdx);};
  var bFs=document.getElementById('btnFs');
  if(bFs){bFs.addEventListener('click',function(){try{if(document.documentElement.requestFullscreen){document.documentElement.requestFullscreen();}else if(window.NavaBridge&&NavaBridge.toggleFullscreen){NavaBridge.toggleFullscreen();}}catch(e){}});}
  var bm=document.getElementById('btnMinus');if(bm){bm.addEventListener('click',function(){window.__navaFont(-3);});}
  var bp=document.getElementById('btnPlus');if(bp){bp.addEventListener('click',function(){window.__navaFont(3);});}
  var bo=document.getElementById('btnOrig');if(bo){bo.addEventListener('click',function(){window.__navaToggleOrig();});}
  window.onYouTubeIframeAPIReady=function(){
    player=new YT.Player('player',{videoId:NAVA.videoId,playerVars:{autoplay:1,controls:1,rel:0,modestbranding:1,playsinline:1,cc_load_policy:0,iv_load_policy:3,fs:1,origin:window.location.origin},events:{
      onReady:function(){ready=true;if(loading)loading.style.display='none';if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onReady)NavaBridge.onReady();}catch(e){}}},
      onStateChange:function(e){if(loading&&(e.data===1||e.data===2||e.data===3))loading.style.display='none';},
      onError:function(e){var code=e&&e.data;var t,m;
        if(code===101||code===150){t='Embedding disabled';m='Owner disabled embedding — you can still use the saved SRT subtitles.';}
        else if(code===100){t='Video unavailable';m='Video unavailable — check that the link is correct. You can still use the saved SRT subtitles.';}
        else{t='Playback error';m='YouTube player error '+code+' — you can still use the saved SRT subtitles.';}
        showNotice(t,m);
        if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onError)NavaBridge.onError(m);}catch(e){}}
      }
    }});
  };
})();
</script>
<script src="https://www.youtube.com/iframe_api"></script>
</body>
</html>
"""

    fun buildPlayerHtml(
        videoId: String,
        title: String,
        cues: List<Cue>,
        target: String,
        sourceLang: String,
        nativeBridge: Boolean,
        fontCss: String = FONT_CSS_MOBILE
    ): String {
        val cuesJson = StringBuilder()
        cuesJson.append('[')
        for ((i, c) in cues.withIndex()) {
            if (i > 0) cuesJson.append(',')
            cuesJson.append("{\"s\":").append(c.startMs.coerceAtLeast(0))
                .append(",\"e\":").append(maxOf(c.endMs, c.startMs + 200))
                .append(",\"t\":").append(jsonEscapeJs(c.text))
                .append(",\"o\":").append(jsonEscapeJs(c.original))
                .append('}')
        }
        cuesJson.append(']')
        val extraControls = if (nativeBridge) "" else
            "<button class=\"ctl\" id=\"btnMinus\" type=\"button\">A-</button>" +
                "<button class=\"ctl\" id=\"btnPlus\" type=\"button\">A+</button>" +
                "<button class=\"ctl\" id=\"btnOrig\" type=\"button\">Show original</button>"
        return PLAYER_TEMPLATE
            .replace("__FONT_CSS__", fontCss)
            .replace("__TITLE__", escapeHtml("$title  ·  Nava subtitles"))
            .replace("__EXTRA_CONTROLS__", extraControls)
            .replace("__VIDEO_ID__", jsonEscapeJs(videoId))
            .replace("__TARGET__", target)
            .replace("__ORIG_LANG__", sourceLang.replace("\"", "").replace("<", ""))
            .replace("__NATIVE_ATTR__", if (nativeBridge) "1" else "0")
            .replace("__NATIVE_JS__", if (nativeBridge) "true" else "false")
            .replace("__RTL__", if (target.equals("fa", ignoreCase = true)) "true" else "false")
            .replace("__CUES__", cuesJson.toString())
    }
}

/**
 * In-memory + on-disk holder for the latest translated YouTube result (survives activity restarts
 * within the same process and process death via `filesDir/youtube/current.json`).
 */
object YouTubeStore {
    data class Result(
        val videoId: String,
        val title: String,
        val sourceLang: String,
        val targetLang: String,
        val alreadyTarget: Boolean,
        val cues: List<YouTubeCaptions.Cue>
    )

    @Volatile
    var current: Result? = null

    private fun filesDir(ctx: Context): File = File(ctx.filesDir, "youtube").apply { mkdirs() }

    fun cacheDir(ctx: Context): File = File(ctx.cacheDir, "youtube").apply { mkdirs() }

    private fun currentFile(ctx: Context): File = File(filesDir(ctx), "current.json")

    fun persist(ctx: Context, r: Result) {
        try {
            val root = JSONObject()
            root.put("videoId", r.videoId)
            root.put("title", r.title)
            root.put("sourceLang", r.sourceLang)
            root.put("targetLang", r.targetLang)
            root.put("alreadyTarget", r.alreadyTarget)
            val arr = JSONArray()
            for (c in r.cues) {
                arr.put(JSONObject().put("s", c.startMs).put("e", c.endMs).put("t", c.text).put("o", c.original))
            }
            root.put("cues", arr)
            currentFile(ctx).writeText(root.toString(), Charsets.UTF_8)
        } catch (_: Throwable) {
        }
        current = r
    }

    fun loadCurrent(ctx: Context): Result? {
        current?.let { return it }
        return try {
            val f = currentFile(ctx)
            if (!f.isFile) return null
            val root = JSONObject(f.readText(Charsets.UTF_8))
            val arr = root.optJSONArray("cues") ?: JSONArray()
            val cues = ArrayList<YouTubeCaptions.Cue>(arr.length())
            for (i in 0 until arr.length()) {
                val c = arr.optJSONObject(i) ?: continue
                cues.add(
                    YouTubeCaptions.Cue(
                        c.optLong("s", 0L),
                        c.optLong("e", 1000L),
                        c.optString("t", ""),
                        c.optString("o", "")
                    )
                )
            }
            val r = Result(
                root.optString("videoId", ""),
                root.optString("title", ""),
                root.optString("sourceLang", ""),
                root.optString("targetLang", "fa"),
                root.optBoolean("alreadyTarget", false),
                cues
            )
            current = r
            r
        } catch (_: Throwable) {
            null
        }
    }

    /** Write the .srt file into cacheDir/youtube and return it (for sharing via SrtFileProvider). */
    fun writeSrt(ctx: Context, r: Result): File {
        val name = "Nava-${r.videoId}-${r.targetLang}.srt"
        val f = File(cacheDir(ctx), name)
        f.writeText(YouTubeCaptions.formatSrt(r.cues), Charsets.UTF_8)
        return f
    }
}

/**
 * Tiny localhost HTTP server (127.0.0.1:0) that serves the generated player page and the
 * embedded Vazirmatn font. Serving over http (not file://) gives YouTube's IFrame API a real
 * referrer/origin, avoiding Error 153.
 */
class YouTubePageServer(private val html: String, private val fontBytes: ByteArray) {
    private var serverSocket: ServerSocket? = null
    var port: Int = 0
        private set

    fun start(): Int {
        val ss = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
        serverSocket = ss
        port = ss.localPort
        Thread({
            while (!ss.isClosed) {
                val sock = try {
                    ss.accept()
                } catch (_: Exception) {
                    if (ss.isClosed) break else continue
                }
                Thread({ handle(sock) }, "nava-yt-http").apply { isDaemon = true; start() }
            }
        }, "nava-yt-server").apply {
            isDaemon = true
            start()
        }
        return port
    }

    private fun handle(sock: java.net.Socket) {
        try {
            sock.use { s ->
                s.soTimeout = 5000
                val reader = BufferedReader(InputStreamReader(s.getInputStream(), Charsets.UTF_8))
                val requestLine = reader.readLine() ?: return
                while (true) {
                    val line = reader.readLine() ?: break
                    if (line.isEmpty()) break
                }
                val path = requestLine.split(" ").getOrNull(1) ?: "/"
                val (status, ctype, body) = when {
                    path.startsWith("/font.ttf") -> Triple("200 OK", "font/ttf", fontBytes)
                    path.startsWith("/player") || path == "/" || path.startsWith("/?") ->
                        Triple("200 OK", "text/html; charset=utf-8", html.toByteArray(Charsets.UTF_8))
                    path.startsWith("/favicon") -> Triple("204 No Content", "image/x-icon", ByteArray(0))
                    else -> Triple("404 Not Found", "text/plain; charset=utf-8", "not found".toByteArray())
                }
                val head = "HTTP/1.1 $status\r\nContent-Type: $ctype\r\nContent-Length: ${body.size}\r\n" +
                    "Cache-Control: no-store\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n"
                val out = s.getOutputStream()
                out.write(head.toByteArray(Charsets.US_ASCII))
                out.write(body)
                out.flush()
            }
        } catch (_: IOException) {
        } catch (_: Exception) {
        }
    }

    fun stop() {
        try {
            serverSocket?.close()
        } catch (_: Exception) {
        }
        serverSocket = null
    }
}
