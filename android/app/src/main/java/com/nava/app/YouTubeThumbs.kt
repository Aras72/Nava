package com.nava.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import android.widget.ImageView
import java.util.concurrent.Executors

/**
 * Very small thumbnail loader for the YouTube search-result list: two background threads, an
 * in-memory LruCache and the cheap 320×180 `mqdefault` JPEGs — no image library dependency.
 * Requests go through [YouTubeCaptions.http] so the same connection path as captions is used.
 */
object YouTubeThumbs {
    private val cache = object : LruCache<String, Bitmap>(6 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
    }
    private val executor = Executors.newFixedThreadPool(2) { r ->
        Thread(r, "nava-yt-thumb").apply { isDaemon = true }
    }
    private val main = Handler(Looper.getMainLooper())

    fun urlFor(videoId: String): String = "https://i.ytimg.com/vi/$videoId/mqdefault.jpg"

    fun load(videoId: String, view: ImageView) {
        val url = urlFor(videoId)
        view.tag = url
        val hit = cache.get(url)
        if (hit != null) {
            view.setImageBitmap(hit)
            return
        }
        view.setImageDrawable(null)
        executor.execute {
            var bmp: Bitmap? = null
            try {
                val (code, bytes) = YouTubeCaptions.http(
                    url,
                    "GET",
                    mapOf(
                        "User-Agent" to YouTubeCaptions.UA_WEB,
                        "Accept" to "image/*"
                    ),
                    null,
                    connectMs = 4000,
                    readMs = 6000
                )
                if (code == 200 && bytes.isNotEmpty()) {
                    bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
                }
            } catch (_: Throwable) {
            }
            val b = bmp
            if (b != null) cache.put(url, b)
            main.post {
                if (view.tag == url && b != null) view.setImageBitmap(b)
            }
        }
    }
}
