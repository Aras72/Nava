package com.nava.app

import kotlin.math.roundToInt
import kotlin.math.sqrt

/**
 * Streaming mono resampler (linear interpolation) from any input rate to 16 kHz.
 * Used for AudioPlaybackCapture, whose AudioRecord may run at 48 / 44.1 kHz.
 */
class Resampler(private val srcRate: Int, private val dstRate: Int = 16000) {
    private val step = srcRate.toDouble() / dstRate.toDouble()
    private var buf = FloatArray(0)
    private var t = 0.0

    fun push(input: FloatArray): FloatArray {
        if (srcRate == dstRate || input.isEmpty()) return input
        val n = buf.size
        val merged = FloatArray(n + input.size)
        System.arraycopy(buf, 0, merged, 0, n)
        System.arraycopy(input, 0, merged, n, input.size)
        val est = (merged.size / step).toInt() + 2
        val out = ArrayList<Float>(est.coerceAtLeast(0))
        var i = t
        while (true) {
            val i0 = i.toInt()
            if (i0 + 1 >= merged.size) break
            val frac = (i - i0).toFloat()
            out.add(merged[i0] * (1f - frac) + merged[i0 + 1] * frac)
            i += step
        }
        val consumed = i.toInt().coerceAtMost(merged.size)
        t = i - consumed
        buf = merged.copyOfRange(consumed, merged.size)
        val res = FloatArray(out.size)
        for (k in out.indices) res[k] = out[k]
        return res
    }

    fun reset() {
        buf = FloatArray(0)
        t = 0.0
    }
}

/** Tiny growable float buffer (avoids boxing for 16 kHz sample loops). */
private class FloatBuf(capacity: Int = 1024) {
    var data = FloatArray(capacity)
        private set
    var size = 0
        private set

    fun clear() {
        size = 0
    }

    fun append(src: FloatArray, from: Int = 0, to: Int = src.size) {
        val n = to - from
        if (n <= 0) return
        ensure(size + n)
        System.arraycopy(src, from, data, size, n)
        size += n
    }

    private fun ensure(need: Int) {
        if (need > data.size) {
            var cap = data.size * 2
            while (cap < need) cap *= 2
            data = data.copyOf(cap)
        }
    }

    fun toArray(from: Int = 0, to: Int = size): FloatArray = data.copyOfRange(from, to)

    fun dropPrefix(n: Int) {
        if (n <= 0) return
        val d = n.coerceAtMost(size)
        val remain = size - d
        if (remain > 0) System.arraycopy(data, d, data, 0, remain)
        size = remain
    }
}

/**
 * Energy-VAD speech chunker for live subtitles (16 kHz mono float PCM).
 * A faithful Kotlin port of the Windows Nava loopback chunker, tuned for low latency while
 * still giving offline tinytranslate whole-enough phrases to read naturally:
 *  - flush after ~360 ms of silence once at least ~450 ms of speech was heard
 *  - never grow a chunk past ~1.6 s of continuous speech (rolling subtitles)
 *  - short blips (< 450 ms) are dropped; a ~260 ms pre-roll keeps the first word intact
 */
class SpeechChunker {

    companion object {
        const val TARGET_RATE = 16000
        const val FRAME_MS = 20
        const val SILENCE_FLUSH_MS = 360
        const val MAX_CHUNK_MS = 1600
        const val MIN_SPEECH_MS = 450
        private const val PRE_ROLL_FRAMES = 13
        private const val TAIL_FRAMES = 8
        private const val END_SILENCE_FRAMES = 10
    }

    private val frameSize = TARGET_RATE * FRAME_MS / 1000 // 320 samples
    private val pending = FloatBuf(frameSize * 4)
    private val preRoll = ArrayDeque<FloatArray>()
    private val chunk = FloatBuf(frameSize * 16)
    private var inSpeech = false
    private var speechFrames = 0
    private var silenceFrames = 0
    private var voicedRunFrames = 0
    private var noise = 0.002f

    private fun threshold(): Float = (noise * 3.0f).coerceIn(0.0025f, 0.03f)

    private fun reset(tail: FloatArray) {
        inSpeech = false
        speechFrames = 0
        silenceFrames = 0
        voicedRunFrames = 0
        chunk.clear()
        preRoll.clear()
        val max = PRE_ROLL_FRAMES * frameSize
        val from = (tail.size - max).coerceAtLeast(0)
        var i = from
        while (i + frameSize <= tail.size) {
            preRoll.addLast(tail.copyOfRange(i, i + frameSize))
            i += frameSize
        }
    }

    /** Feed 16 kHz mono samples; returns any completed speech chunks. */
    fun push(samples: FloatArray): List<FloatArray> {
        val out = ArrayList<FloatArray>()
        if (samples.isEmpty()) return out
        pending.append(samples)
        var off = 0
        while (pending.size - off >= frameSize) {
            val frame = pending.data.copyOfRange(off, off + frameSize)
            off += frameSize
            var sum = 0f
            for (s in frame) sum += s * s
            val rms = sqrt(sum / frameSize)
            val speech = rms.isFinite() && rms > threshold()

            if (!inSpeech) {
                preRoll.addLast(frame)
                val maxFrames = PRE_ROLL_FRAMES + 1
                while (preRoll.size > maxFrames) preRoll.removeFirst()
                if (speech) {
                    voicedRunFrames++
                    // Two voiced frames in a row start a chunk (a single spike is ignored).
                    if (voicedRunFrames >= 2) {
                        inSpeech = true
                        chunk.clear()
                        for (p in preRoll) chunk.append(p)
                        speechFrames = 2
                        silenceFrames = 0
                        preRoll.clear()
                    }
                } else {
                    voicedRunFrames = 0
                    noise = (noise * 0.97f + rms * 0.03f).coerceIn(0f, 0.02f)
                }
                continue
            }

            chunk.append(frame)
            if (speech) {
                speechFrames++
                silenceFrames = 0
            } else {
                silenceFrames++
            }

            val silenceMs = silenceFrames * FRAME_MS
            val chunkMs = (chunk.size / frameSize) * FRAME_MS

            if (silenceMs >= SILENCE_FLUSH_MS) {
                if (speechFrames * FRAME_MS >= MIN_SPEECH_MS) {
                    // Trim the trailing silence down to a short breath.
                    val dropFrames = (silenceFrames - END_SILENCE_FRAMES).coerceAtLeast(0)
                    val keepLen = (chunk.size - dropFrames * frameSize).coerceAtLeast(0)
                    val tail = chunk.toArray(keepLen, chunk.size)
                    val pcm = chunk.toArray(0, keepLen)
                    if (pcm.isNotEmpty()) out.add(pcm)
                    reset(tail)
                } else {
                    // Too short to be speech: a blip. Drop it, keep the tail as pre-roll.
                    val n = chunk.size
                    val from = (n - TAIL_FRAMES * frameSize).coerceAtLeast(0)
                    val tail = chunk.toArray(from, n)
                    reset(tail)
                }
            } else if (chunkMs >= MAX_CHUNK_MS) {
                // Continuous speech: flush a rolling chunk and keep a small overlap.
                val n = chunk.size
                val from = (n - TAIL_FRAMES * frameSize).coerceAtLeast(0)
                val tail = chunk.toArray(from, n)
                val pcm = chunk.toArray()
                if (pcm.isNotEmpty()) out.add(pcm)
                reset(tail)
            }
        }
        // Drop consumed samples from the pending buffer.
        if (off > 0) pending.dropPrefix(off)
        return out
    }
}
