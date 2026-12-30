package com.nava.app

import android.content.Context
import org.json.JSONObject
import java.io.File

/**
 * Local 5-day history, stored as JSON lines under `filesDir/history.jsonl`.
 * Newest entries first on read; entries older than 5 days or beyond 200 items are dropped.
 */
object HistoryStore {

    private const val FILE_NAME = "history.jsonl"
    private const val MAX_AGE_MS = 5L * 24L * 60L * 60L * 1000L
    private const val MAX_ITEMS = 200
    private val lock = Any()

    data class Item(val time: Long, val label: String, val text: String)

    private fun file(ctx: Context): File = File(ctx.applicationContext.filesDir, FILE_NAME)

    fun add(ctx: Context, label: String, text: String) {
        val t = text.trim()
        if (t.isEmpty()) return
        synchronized(lock) {
            try {
                val f = file(ctx)
                val now = System.currentTimeMillis()
                val obj = JSONObject()
                    .put("t", now)
                    .put("l", label)
                    .put("x", t)
                f.appendText(obj.toString() + "\n", Charsets.UTF_8)
                pruneLocked(f, now)
            } catch (_: Exception) {
            }
        }
    }

    private fun pruneLocked(f: File, now: Long) {
        val all = readAllLocked(f)
        val fresh = all.filter { now - it.time <= MAX_AGE_MS }
        if (fresh.size == all.size && fresh.size <= MAX_ITEMS) return
        val keep = if (fresh.size > MAX_ITEMS) fresh.takeLast(MAX_ITEMS) else fresh
        val sb = StringBuilder()
        for (it in keep) {
            val obj = JSONObject().put("t", it.time).put("l", it.label).put("x", it.text)
            sb.append(obj.toString()).append('\n')
        }
        f.writeText(sb.toString(), Charsets.UTF_8)
    }

    private fun readAllLocked(f: File): List<Item> {
        if (!f.isFile) return emptyList()
        val out = ArrayList<Item>()
        try {
            f.forEachLine { line ->
                val s = line.trim()
                if (s.isEmpty()) return@forEachLine
                try {
                    val o = JSONObject(s)
                    val t = o.optLong("t", 0L)
                    val l = o.optString("l", "")
                    val x = o.optString("x", "")
                    if (t > 0L && x.isNotEmpty()) out.add(Item(t, l, x))
                } catch (_: Exception) {
                }
            }
        } catch (_: Exception) {
        }
        return out
    }

    /** Newest first, only items from the last 5 days. */
    fun list(ctx: Context): List<Item> {
        synchronized(lock) {
            return try {
                val now = System.currentTimeMillis()
                readAllLocked(file(ctx))
                    .filter { now - it.time <= MAX_AGE_MS }
                    .sortedByDescending { it.time }
            } catch (_: Exception) {
                emptyList()
            }
        }
    }

    fun clear(ctx: Context) {
        synchronized(lock) {
            try {
                file(ctx).delete()
            } catch (_: Exception) {
            }
        }
    }
}
