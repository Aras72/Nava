package com.nava.app

import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import java.util.Locale

/** One YouTube search result (no API key — InnerTube WEB search + ytInitialData fallback). */
data class VideoItem(
    val videoId: String,
    val title: String,
    val channel: String,
    val duration: String,
    val views: String,
    val published: String,
    val thumbUrl: String
)

/** What the user typed into the YouTube box. */
sealed class YouTubeInput {
    /** A valid YouTube link or raw 11-character id → translate its captions. */
    data class Video(val videoId: String) : YouTubeInput()

    /** Anything that is not a link → search YouTube for this phrase. */
    data class Search(val query: String) : YouTubeInput()

    /** Empty input or a malformed / non-YouTube link. */
    object Invalid : YouTubeInput()
}

/**
 * Direct YouTube search without any API key: first the InnerTube `youtubei/v1/search` WEB endpoint,
 * falling back to the public results page and its embedded `ytInitialData` JSON — the same proven
 * approach as Nava TV. Results are parsed from `videoRenderer` objects anywhere in the response
 * (robust to layout changes). HTTP goes through [YouTubeCaptions.http], the same path the caption
 * fetcher uses (so the phone's VPN / system connection applies exactly the same way).
 */
object YouTubeSearch {
    private const val WEB_CLIENT_VERSION = "2.20241202.01.00"

    private val BARE_TLDS = setOf(
        "com", "org", "net", "ir", "io", "tv", "me", "co", "app", "dev", "ai", "info",
        "edu", "gov", "uk", "de", "fr", "ru", "tr", "xyz", "site", "online", "ly", "gl",
        "be", "video", "link"
    )

    class SearchException(message: String) : Exception(message)

    /**
     * True when the text is a link (scheme, `www.`, a YouTube host or a bare domain such as
     * `example.com/watch?v=…`) rather than a search phrase. Keeps a mistyped link from silently
     * turning into a YouTube search and rejects non-YouTube links.
     */
    fun looksLikeUrl(input: String): Boolean {
        val s = input.trim()
        if (s.isEmpty()) return false
        val lower = s.lowercase(Locale.US)
        if (lower.contains("://") || lower.startsWith("www.")) return true
        if (lower.contains("youtube.com") || lower.contains("youtu.be") || lower.contains("youtube-nocookie")) {
            return true
        }
        if (s.any { it.isWhitespace() }) return false
        val hostPart = lower.substringBefore('/').substringBefore('?').substringBefore('#')
        val dot = hostPart.lastIndexOf('.')
        if (dot > 0) {
            val tld = hostPart.substring(dot + 1)
            if (tld in BARE_TLDS) return true
        }
        return false
    }

    /** Decide what the YouTube box contains: a video link/id, a search phrase, or invalid input. */
    fun parseInput(input: String): YouTubeInput {
        val s = input.trim()
        if (s.isEmpty()) return YouTubeInput.Invalid
        YouTubeCaptions.extractVideoId(s)?.let { return YouTubeInput.Video(it) }
        if (looksLikeUrl(s)) return YouTubeInput.Invalid
        val q = s.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
        return if (q.isEmpty()) YouTubeInput.Invalid else YouTubeInput.Search(q)
    }

    /** Blocking search — call from a background thread. */
    fun search(query: String): List<VideoItem> {
        val q = query.trim()
        if (q.isEmpty()) throw SearchException("Type something to search.")
        var lastErr = "network error"

        // 1. InnerTube search POST (same WEB client as the caption fetcher)
        try {
            val body = JSONObject().apply {
                put(
                    "context",
                    JSONObject().put(
                        "client",
                        JSONObject().apply {
                            put("clientName", "WEB")
                            put("clientVersion", WEB_CLIENT_VERSION)
                            put("hl", "en")
                            put("gl", "US")
                        }
                    )
                )
                put("query", q)
            }.toString()
            val (code, bytes) = YouTubeCaptions.http(
                "https://www.youtube.com/youtubei/v1/search?prettyPrint=false",
                "POST",
                mapOf(
                    "User-Agent" to YouTubeCaptions.UA_WEB,
                    "Content-Type" to "application/json",
                    "X-YouTube-Client-Name" to "1",
                    "X-YouTube-Client-Version" to WEB_CLIENT_VERSION,
                    "Origin" to "https://www.youtube.com",
                    "Referer" to "https://www.youtube.com/",
                    "Accept-Language" to "en-US,en;q=0.9"
                ),
                body.toByteArray(Charsets.UTF_8),
                connectMs = 5000,
                readMs = 12000
            )
            if (code == 200) {
                val items = parseSearchResults(String(bytes, Charsets.UTF_8))
                if (items.isNotEmpty()) return items
                lastErr = "no results"
            } else {
                lastErr = "HTTP $code"
            }
        } catch (t: Throwable) {
            lastErr = t.message ?: t.javaClass.simpleName
        }

        // 2. Public results page fallback: ytInitialData inside the HTML
        try {
            val enc = URLEncoder.encode(q, "UTF-8")
            val url = "https://www.youtube.com/results?search_query=$enc&hl=en&gl=US"
            val (code, bytes) = YouTubeCaptions.http(
                url, "GET",
                mapOf(
                    "User-Agent" to YouTubeCaptions.UA_WEB,
                    "Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    "Accept-Language" to "en-US,en;q=0.9"
                ),
                null,
                connectMs = 5000,
                readMs = 12000
            )
            if (code == 200) {
                val json = extractYtInitialData(String(bytes, Charsets.UTF_8))
                if (json != null) {
                    val items = parseSearchResults(json)
                    if (items.isNotEmpty()) return items
                    lastErr = "no results"
                } else {
                    lastErr = "search response not found"
                }
            } else {
                lastErr = "HTTP $code"
            }
        } catch (t: Throwable) {
            lastErr = t.message ?: t.javaClass.simpleName
        }

        throw SearchException("Search failed — $lastErr")
    }

    /** Find the embedded `ytInitialData` JSON object inside a results HTML page. */
    fun extractYtInitialData(html: String): String? {
        val marker = "ytInitialData"
        var from = 0
        while (true) {
            val rel = html.indexOf(marker, from)
            if (rel < 0) return null
            val afterStart = rel + marker.length
            var brace = -1
            var i = afterStart
            val lim = minOf(html.length, afterStart + 64)
            while (i < lim) {
                val ch = html[i]
                if (ch == '{') {
                    brace = i
                    break
                }
                if (ch != ':' && ch != '=' && ch != ' ' && ch != '\n' && ch != '\r' && ch != '\t' && ch != '"') {
                    break
                }
                i++
            }
            if (brace >= 0) {
                val end = findMatchingBrace(html, brace)
                if (end >= 0) return html.substring(brace, end + 1)
            }
            from = afterStart
        }
    }

    private fun findMatchingBrace(s: String, start: Int): Int {
        if (start >= s.length || s[start] != '{') return -1
        var depth = 0
        var inStr = false
        var esc = false
        for (i in start until s.length) {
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
        }
        return -1
    }

    /**
     * Parse search results from an InnerTube `youtubei/v1/search` response or the `ytInitialData`
     * JSON of the public results page. Every `videoRenderer` is read in display order, duplicate
     * ids are dropped, and entries with an odd id or an empty title are skipped (max 40).
     */
    fun parseSearchResults(json: String): List<VideoItem> {
        return try {
            val root = JSONObject(json)
            val out = ArrayList<VideoItem>()
            for (section in sectionsFrom(root)) {
                collectVideoRenderers(section, out, 40)
                if (out.size >= 40) break
            }
            out.distinctBy { it.videoId }
        } catch (_: Throwable) {
            emptyList()
        }
    }

    /** Section objects in display order, from the two known ytInitialData search layouts. */
    private fun sectionsFrom(root: JSONObject): List<JSONObject> {
        val out = ArrayList<JSONObject>()
        fun addArray(arr: JSONArray?) {
            if (arr == null) return
            for (i in 0 until arr.length()) arr.optJSONObject(i)?.let { out.add(it) }
        }
        val contents = root.optJSONObject("contents")
        val primary = contents?.optJSONObject("twoColumnSearchResultsRenderer")?.optJSONObject("primaryContents")
        addArray(primary?.optJSONObject("sectionListRenderer")?.optJSONArray("contents"))
        addArray(contents?.optJSONObject("sectionListRenderer")?.optJSONArray("contents"))
        val cmds = root.optJSONArray("onResponseReceivedCommands")
        if (cmds != null) {
            for (i in 0 until cmds.length()) {
                val c = cmds.optJSONObject(i) ?: continue
                val append = c.optJSONObject("appendContinuationItemsAction") ?: continue
                addArray(append.optJSONArray("continuationItems"))
            }
        }
        return out
    }

    private fun collectVideoRenderers(node: Any?, out: MutableList<VideoItem>, limit: Int) {
        if (out.size >= limit) return
        when (node) {
            is JSONObject -> {
                val vr = node.optJSONObject("videoRenderer")
                if (vr != null) {
                    parseVideoRenderer(vr)?.let { item ->
                        if (out.none { it.videoId == item.videoId }) out.add(item)
                    }
                    if (out.size >= limit) return
                }
                val keys = node.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    if (k == "videoRenderer") continue
                    val v = node.opt(k)
                    if (v is JSONObject || v is JSONArray) collectVideoRenderers(v, out, limit)
                    if (out.size >= limit) return
                }
            }
            is JSONArray -> {
                for (i in 0 until node.length()) {
                    if (out.size >= limit) return
                    val v = node.opt(i)
                    if (v is JSONObject || v is JSONArray) collectVideoRenderers(v, out, limit)
                }
            }
        }
    }

    private fun parseVideoRenderer(vr: JSONObject): VideoItem? {
        val id = vr.optString("videoId", "").trim()
        if (id.length != 11) return null
        val title = (textOf(vr.optJSONObject("title")) ?: vr.optJSONObject("headline")?.let { textOf(it) } ?: "").trim()
        if (title.isEmpty()) return null
        val channel = (
            vr.optJSONObject("ownerText")?.let { textOf(it) }
                ?: vr.optJSONObject("longBylineText")?.let { textOf(it) }
                ?: vr.optJSONObject("shortBylineText")?.let { textOf(it) }
                ?: ""
            ).trim()
        val duration = vr.optJSONObject("lengthText")?.optString("simpleText", "")?.trim().orEmpty()
        val views = (
            vr.optJSONObject("shortViewCountText")?.let { textOf(it) }
                ?: vr.optJSONObject("viewCountText")?.let { textOf(it) }
                ?: ""
            ).trim()
        val published = vr.optJSONObject("publishedTimeText")?.optString("simpleText", "")?.trim().orEmpty()
        val thumbs = vr.optJSONObject("thumbnail")?.optJSONArray("thumbnails")
        var thumb = ""
        if (thumbs != null && thumbs.length() > 0) {
            thumb = thumbs.optJSONObject(thumbs.length() - 1)?.optString("url", "").orEmpty()
        }
        if (thumb.startsWith("//")) thumb = "https:$thumb"
        if (thumb.isEmpty()) thumb = "https://i.ytimg.com/vi/$id/mqdefault.jpg"
        return VideoItem(id, title, channel, duration, views, published, thumb)
    }

    private fun textOf(o: JSONObject?): String? {
        if (o == null) return null
        val simple = o.optString("simpleText", "")
        if (simple.isNotEmpty()) return simple
        val runs = o.optJSONArray("runs") ?: return null
        val sb = StringBuilder()
        for (i in 0 until runs.length()) {
            sb.append(runs.optJSONObject(i)?.optString("text", "") ?: "")
        }
        return sb.toString()
    }
}
