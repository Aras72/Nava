package com.nava.tv

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import android.widget.ImageView
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Very small thumbnail loader for the search grid: 2 background threads, an in-memory LruCache
 * and the cheap 320×180 `mqdefault` JPEGs — no image library dependency.
 */
object ThumbLoader {
    private val cache = LruCache<String, Bitmap>(48)
    private val executor: ExecutorService = Executors.newFixedThreadPool(2) { r ->
        Thread(r, "nava-tv-thumb").apply { isDaemon = true }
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
                val r = Net.request(
                    url, "GET",
                    mapOf(
                        "User-Agent" to "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                        "Accept" to "image/*"
                    ),
                    null, connectMs = 4000, readMs = 6000, maxBody = 512 * 1024
                )
                if (r.code == 200 && r.bytes.isNotEmpty()) {
                    bmp = BitmapFactory.decodeByteArray(r.bytes, 0, r.bytes.size)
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
