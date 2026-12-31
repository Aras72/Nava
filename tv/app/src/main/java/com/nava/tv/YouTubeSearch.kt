package com.nava.tv

import org.json.JSONArray
import org.json.JSONObject

data class VideoItem(
    val videoId: String,
    val title: String,
    val channel: String,
    val duration: String,
    val views: String,
    val published: String,
    val thumbUrl: String
)

/**
 * YouTube search without any API key: first the InnerTube `youtubei/v1/search` WEB endpoint,
 * falling back to the public results page and its embedded `ytInitialData` JSON. Results are
 * parsed from `videoRenderer` objects anywhere in the response (robust to layout changes).
 */
object YouTubeSearch {
    private const val UA_WEB =
        "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    private const val WEB_CLIENT_VERSION = "2.20241202.01.00"

    class SearchException(message: String) : Exception(message)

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
            val r = Net.request(
                "https://www.youtube.com/youtubei/v1/search?prettyPrint=false",
                "POST",
                mapOf(
                    "User-Agent" to UA_WEB,
                    "Content-Type" to "application/json",
                    "X-YouTube-Client-Name" to "1",
                    "X-YouTube-Client-Version" to WEB_CLIENT_VERSION,
                    "Origin" to "https://www.youtube.com",
                    "Referer" to "https://www.youtube.com/",
                    "Accept-Language" to "en-US,en;q=0.9"
                ),
                body.toByteArray(Charsets.UTF_8),
                connectMs = 5000, readMs = 12000, maxBody = 4 * 1024 * 1024
            )
            if (r.code == 200) {
                val items = parseSearchResults(r.text)
                if (items.isNotEmpty()) return items
                lastErr = "no results"
            } else {
                lastErr = "HTTP ${r.code}"
            }
        } catch (t: Throwable) {
            lastErr = t.message ?: t.javaClass.simpleName
        }

        // 2. Public results page fallback: ytInitialData inside the HTML
        try {
            val url = "https://www.youtube.com/results?search_query=${Net.urlEncode(q)}&hl=en&gl=US"
            val r = Net.request(
                url, "GET",
                mapOf(
                    "User-Agent" to UA_WEB,
                    "Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    "Accept-Language" to "en-US,en;q=0.9"
                ),
                null, connectMs = 5000, readMs = 12000, maxBody = 4 * 1024 * 1024
            )
            if (r.code == 200) {
                val json = extractYtInitialData(r.text)
                if (json != null) {
                    val items = parseSearchResults(json)
                    if (items.isNotEmpty()) return items
                    lastErr = "no results"
                } else {
                    lastErr = "search response not found"
                }
            } else {
                lastErr = "HTTP ${r.code}"
            }
        } catch (t: Throwable) {
            lastErr = t.message ?: t.javaClass.simpleName
        }

        throw SearchException("Search failed — $lastErr")
    }

    fun extractYtInitialData(html: String): String? = JsonText.extractObjectAfter(html, "ytInitialData")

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
