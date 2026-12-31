package com.nava.tv

import android.content.Context
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * Fetches captions, translates every merged cue and persists ONLY the latest result
 * (`filesDir/youtube/current.json`). Runs on a background thread; progress is reported as
 * (percent, status text).
 *
 * Translation path (no local models on TV):
 *  - optional Gemini key → batched subtitle requests (2 parallel workers, ~20 lines per request)
 *  - free chain for every remaining line → Google gtx → Google dict → MyMemory → Lingva
 *    (4 parallel workers; the last good provider is tried first)
 *  - a line that still fails keeps its original text, and the whole job fails only if every
 *    single line failed.
 */
object TranslationPipeline {
    data class Progress(val percent: Int, val status: String)

    class CancelledException : Exception("Cancelled")

    /** Groups cue indices into Gemini batches: max [maxLines] lines and [maxChars] characters. */
    fun groupForGemini(texts: List<String>, maxLines: Int = 20, maxChars: Int = 1600): List<List<Pair<Int, String>>> {
        val groups = ArrayList<List<Pair<Int, String>>>()
        var cur = ArrayList<Pair<Int, String>>()
        var chars = 0
        for ((i, t) in texts.withIndex()) {
            val len = t.length + 8
            if (cur.isNotEmpty() && (cur.size >= maxLines || chars + len > maxChars)) {
                groups.add(cur)
                cur = ArrayList()
                chars = 0
            }
            cur.add(Pair(i, t))
            chars += len
        }
        if (cur.isNotEmpty()) groups.add(cur)
        return groups
    }

    private fun checkCancel(cancel: AtomicBoolean) {
        if (cancel.get()) throw CancelledException()
    }

    fun run(
        ctx: Context,
        videoId: String,
        target: String,
        cancel: AtomicBoolean,
        onProgress: (Progress) -> Unit
    ): YouTubeStore.Result {
        onProgress(Progress(2, "Fetching captions…"))
        val fetched = YouTubeCaptions.fetch(videoId, target)
        checkCancel(cancel)
        val n = fetched.cues.size
        val out = ArrayList<YouTubeCaptions.Cue>(n)

        if (fetched.alreadyTarget) {
            for (c in fetched.cues) out.add(YouTubeCaptions.Cue(c.startMs, c.endMs, c.text, c.text))
        } else {
            val srcNorm = YouTubeCaptions.normalizeLang(fetched.sourceLang)
            val srcForChain = srcNorm ?: fetched.sourceLang
            if (srcNorm != null && srcNorm == target) {
                for (c in fetched.cues) out.add(YouTubeCaptions.Cue(c.startMs, c.endMs, c.text, c.text))
            } else {
                val translated = arrayOfNulls<String>(n)
                val done = AtomicInteger(0)
                val lastErr = AtomicReference("")
                val lastPct = AtomicInteger(-1)
                val total = n.coerceAtLeast(1)

                fun report() {
                    val d = done.get()
                    val pct = (d * 100 / total).coerceIn(0, 100)
                    if (pct != lastPct.getAndSet(pct) || d == n) {
                        onProgress(Progress(pct, "Translating $pct% ($d / $n lines)…"))
                    }
                }

                onProgress(Progress(3, "Translating 0% (0 / $n lines)…"))

                // 1. Optional Gemini batches (fast and quota-friendly: ~20 lines per request)
                val key = AppPrefs.geminiKey(ctx).trim()
                if (key.isNotEmpty() && OnlineTranslator.geminiAvailable(key)) {
                    val groups = groupForGemini(fetched.cues.map { it.text })
                    val next = AtomicInteger(0)
                    val workers = minOf(2, groups.size)
                    val threads = ArrayList<Thread>(workers)
                    for (w in 0 until workers) {
                        val t = Thread({
                            while (!cancel.get()) {
                                if (!OnlineTranslator.geminiAvailable(key)) break
                                val g = next.getAndIncrement()
                                if (g >= groups.size) break
                                val group = groups[g]
                                val res = try {
                                    OnlineTranslator.geminiBatch(group.map { it.second }, srcNorm, target, key)
                                } catch (_: Throwable) {
                                    null
                                }
                                if (res != null && res.size == group.size) {
                                    for ((k, pair) in group.withIndex()) {
                                        val tr = res[k].trim()
                                        if (tr.isNotEmpty()) translated[pair.first] = tr
                                    }
                                    done.addAndGet(group.size)
                                    report()
                                }
                                // A failed batch (parse mismatch / error) falls back to the free chain
                                // for its lines: they simply stay null here.
                            }
                        }, "nava-tv-gemini-$w")
                        threads.add(t)
                        t.start()
                    }
                    for (t in threads) {
                        try {
                            t.join()
                        } catch (_: InterruptedException) {
                        }
                    }
                }
                checkCancel(cancel)

                // 2. Free chain for the remaining lines (small parallel pool)
                val remaining = ArrayList<Int>()
                for (i in 0 until n) {
                    if (translated[i] == null || translated[i]!!.isEmpty()) remaining.add(i)
                }
                if (remaining.isNotEmpty()) {
                    val next = AtomicInteger(0)
                    val workers = minOf(4, remaining.size)
                    val threads = ArrayList<Thread>(workers)
                    for (w in 0 until workers) {
                        val t = Thread({
                            while (!cancel.get()) {
                                val r = next.getAndIncrement()
                                if (r >= remaining.size) break
                                val i = remaining[r]
                                var tr = ""
                                try {
                                    tr = OnlineTranslator.translate(fetched.cues[i].text, srcForChain, target).text.trim()
                                } catch (t: Throwable) {
                                    lastErr.set(t.message ?: t.javaClass.simpleName)
                                }
                                if (tr.isNotEmpty()) translated[i] = tr
                                done.incrementAndGet()
                                report()
                            }
                        }, "nava-tv-tr-$w")
                        threads.add(t)
                        t.start()
                    }
                    for (t in threads) {
                        try {
                            t.join()
                        } catch (_: InterruptedException) {
                        }
                    }
                }
                checkCancel(cancel)

                var okCount = 0
                for (i in 0 until n) {
                    val c = fetched.cues[i]
                    val tr = translated[i]
                    if (!tr.isNullOrEmpty()) {
                        okCount++
                        out.add(YouTubeCaptions.Cue(c.startMs, c.endMs, tr, c.text))
                    } else {
                        out.add(YouTubeCaptions.Cue(c.startMs, c.endMs, c.text, c.text))
                    }
                }
                if (okCount == 0) {
                    val detail = lastErr.get().ifBlank { "no translation provider answered" }
                    throw TranslationException("Translation failed — $detail")
                }
            }
        }

        checkCancel(cancel)
        val res = YouTubeStore.Result(
            videoId = videoId,
            title = fetched.title,
            sourceLang = fetched.sourceLang,
            targetLang = target,
            alreadyTarget = fetched.alreadyTarget,
            cues = out
        )
        YouTubeStore.persist(ctx, res)
        onProgress(Progress(100, "Ready! ${out.size} lines"))
        return res
    }
}
