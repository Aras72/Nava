package com.nava.app

import android.content.Context
import java.io.BufferedInputStream
import java.io.File
import java.io.FileOutputStream
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.zip.GZIPInputStream

/**
 * Lazy model downloads. Nothing here ever runs at startup: models are downloaded only when the
 * user taps "Download models" (or lazily, on first use, if already present).
 *
 * Layout under `context.filesDir`:
 *   models/en-fa.tzf, silero_vad.onnx, tinylid.bin, [tr-az.tzf]
 *   models/tinytranslate/core.ttpack, en.ttpack, en_in.ttpack, en_out.ttpack, fa*, tr*
 *
 * Every file is streamed from its `.gz` on the host, decompressed with Android's built-in
 * GZIPInputStream straight to `<name>.part`, then renamed atomically. Sources are tried in
 * order with a final fallback to this repository's `models-backup-2026-12` release (the same
 * 14 files), so downloads keep working even if upstream disappears.
 */
object ModelManager {

    private const val BACKUP_BASE = "https://github.com/Aras72/Nava/releases/download/models-backup-2026-12/"

    private val ASR_BASES = arrayOf(
        "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/",
        "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models/",
        BACKUP_BASE
    )

    private val TR_BASES = arrayOf(
        "https://raw.githubusercontent.com/dkaraush/tinytranslate/7a5531ca12c0712394664dd7dc9f94d888c9a6c5/models/",
        "https://raw.githubusercontent.com/dkaraush/tinytranslate/main/models/",
        BACKUP_BASE
    )

    data class ModelFile(val gz: String, val raw: String, val subdir: String, val minBytes: Long)

    /** Core speech models required for offline dictation (EN + FA + VAD + language ID). */
    val CORE_FILES = listOf(
        ModelFile("en-fa.tzf.gz", "en-fa.tzf", "", 1_000_000),
        ModelFile("silero_vad.onnx.gz", "silero_vad.onnx", "", 100_000),
        ModelFile("tinylid.bin.gz", "tinylid.bin", "", 100_000)
    )

    /** Optional Turkish (+ Azerbaijani) speech model, ~31 MB compressed. */
    val TR_SPEECH = listOf(
        ModelFile("tr-az.tzf.gz", "tr-az.tzf", "", 1_000_000)
    )

    /** Translation packs: core + en/fa/tr vocab & private layers, ~75 MB compressed. */
    val TR_PACKS = listOf(
        ModelFile("core.ttpack.gz", "core.ttpack", "tinytranslate", 500_000),
        ModelFile("en.ttpack.gz", "en.ttpack", "tinytranslate", 100_000),
        ModelFile("en_in.ttpack.gz", "en_in.ttpack", "tinytranslate", 100_000),
        ModelFile("en_out.ttpack.gz", "en_out.ttpack", "tinytranslate", 100_000),
        ModelFile("fa.ttpack.gz", "fa.ttpack", "tinytranslate", 100_000),
        ModelFile("fa_in.ttpack.gz", "fa_in.ttpack", "tinytranslate", 100_000),
        ModelFile("fa_out.ttpack.gz", "fa_out.ttpack", "tinytranslate", 100_000),
        ModelFile("tr.ttpack.gz", "tr.ttpack", "tinytranslate", 100_000),
        ModelFile("tr_in.ttpack.gz", "tr_in.ttpack", "tinytranslate", 100_000),
        ModelFile("tr_out.ttpack.gz", "tr_out.ttpack", "tinytranslate", 100_000)
    )

    fun modelsDir(ctx: Context): File = File(ctx.filesDir, "models")

    fun trDir(ctx: Context): File = File(ctx.filesDir, "models/tinytranslate")

    fun fileFor(ctx: Context, f: ModelFile): File =
        if (f.subdir.isEmpty()) File(modelsDir(ctx), f.raw) else File(modelsDir(ctx), f.subdir + "/" + f.raw)

    fun isReady(ctx: Context, f: ModelFile): Boolean {
        val p = fileFor(ctx, f)
        return p.isFile && p.length() >= f.minBytes
    }

    fun missing(ctx: Context, files: List<ModelFile>): List<ModelFile> = files.filter { !isReady(ctx, it) }

    fun coreReady(ctx: Context): Boolean = CORE_FILES.all { isReady(ctx, it) }

    fun turkishReady(ctx: Context): Boolean = TR_SPEECH.all { isReady(ctx, it) }

    fun translatorReady(ctx: Context): Boolean = TR_PACKS.all { isReady(ctx, it) }

    /**
     * Download every missing file from [files]. `asrSources` picks the ASR source list
     * (HuggingFace / dkaraush / backup); otherwise the tinytranslate source list.
     * [onProgress] is invoked on the calling (background) thread.
     * Returns null on success, or an error message.
     */
    fun download(
        ctx: Context,
        files: List<ModelFile>,
        asrSources: Boolean,
        onProgress: (index: Int, count: Int, name: String, frac: Float) -> Unit
    ): String? {
        val pending = missing(ctx, files)
        if (pending.isEmpty()) return null
        val bases = if (asrSources) ASR_BASES else TR_BASES
        pending.forEachIndexed { index, f ->
            val dest = fileFor(ctx, f)
            dest.parentFile?.mkdirs()
            var lastErr = "unknown error"
            var ok = false
            for (base in bases) {
                try {
                    downloadOne(base + f.gz, dest, f.minBytes) { frac ->
                        onProgress(index, pending.size, f.gz, frac)
                    }
                    ok = true
                    break
                } catch (e: Exception) {
                    lastErr = e.message ?: e.javaClass.simpleName
                    try {
                        File(dest.path + ".part").delete()
                    } catch (_: Exception) {
                    }
                }
            }
            if (!ok) return "Download of ${f.gz} failed: $lastErr"
            onProgress(index + 1, pending.size, f.gz, 1f)
        }
        return null
    }

    private class CountingInputStream(private val inner: InputStream) : FilterInputStream(inner) {
        var count: Long = 0
            private set

        override fun read(): Int {
            val b = super.read()
            if (b >= 0) count++
            return b
        }

        override fun read(b: ByteArray, off: Int, len: Int): Int {
            val n = super.read(b, off, len)
            if (n > 0) count += n
            return n
        }
    }

    private fun downloadOne(url: String, dest: File, minBytes: Long, onFrac: (Float) -> Unit) {
        val part = File(dest.path + ".part")
        if (part.exists()) part.delete()
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 30_000
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "Nava-Android/1.0")
            setRequestProperty("Accept", "*/*")
        }
        try {
            val code = conn.responseCode
            if (code != 200) throw IOException("HTTP $code")
            val total = conn.contentLengthLong
            val counting = CountingInputStream(BufferedInputStream(conn.inputStream))
            GZIPInputStream(counting).use { gz ->
                FileOutputStream(part).use { out ->
                    val buf = ByteArray(64 * 1024)
                    var lastReport = 0L
                    while (true) {
                        val n = gz.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        if (total > 0 && counting.count - lastReport > 512 * 1024) {
                            lastReport = counting.count
                            onFrac((counting.count.toFloat() / total.toFloat()).coerceIn(0f, 0.99f))
                        }
                    }
                    out.flush()
                }
            }
            if (part.length() < minBytes) throw IOException("file too small (${part.length()} bytes)")
            if (dest.exists()) dest.delete()
            if (!part.renameTo(dest)) throw IOException("cannot finalize file")
        } finally {
            try {
                conn.disconnect()
            } catch (_: Exception) {
            }
        }
    }
}
