package com.nava.app

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import org.json.JSONArray
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL

/** One published Android build on GitHub Releases (tag android-vX.Y.Z). */
data class AndroidRelease(
    val version: String,
    val tag: String,
    val apkUrl: String,
    val apkSize: Long,
    val pageUrl: String
)

/**
 * Dependency-free in-app updater for Nava for Android.
 *
 * Reads GitHub Releases for Aras72/Nava, considers only `android-v*` tags (Windows `v*` and
 * `models-backup-*` releases are ignored), compares the semantic version with the installed one,
 * downloads `Nava.apk` into cacheDir/updates and hands it to Android's package installer through
 * [UpdateFileProvider]. Every CI build is signed with the same debug keystore, so the new APK
 * installs in place over the running version — downloaded models and settings stay untouched.
 */
object UpdateChecker {

    private const val REPO = "Aras72/Nava"
    private const val API_URL = "https://api.github.com/repos/$REPO/releases?per_page=30"
    private const val TAG_PREFIX = "android-v"
    private const val APK_NAME = "Nava.apk"
    private const val USER_AGENT = "Nava-Android-Update"

    /** Used only if the package manager cannot report the version name. */
    const val FALLBACK_VERSION = "1.0.2"

    fun currentVersion(context: Context): String = try {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: FALLBACK_VERSION
    } catch (t: Throwable) {
        FALLBACK_VERSION
    }

    /** "1.2.3" -> [1, 2, 3]; tolerant of a leading v, suffixes like "-beta" and missing parts. */
    private fun parts(version: String): List<Int> {
        val core = version.trim().removePrefix("v").substringBefore('-').substringBefore('+')
        if (core.isEmpty()) return emptyList()
        return core.split('.').map { it.trim().toIntOrNull() ?: 0 }
    }

    /** > 0 when [a] is newer than [b], < 0 when older, 0 when equal. */
    fun compareVersions(a: String, b: String): Int {
        val pa = parts(a)
        val pb = parts(b)
        val n = maxOf(pa.size, pb.size)
        for (i in 0 until n) {
            val x = pa.getOrElse(i) { 0 }
            val y = pb.getOrElse(i) { 0 }
            if (x != y) return x.compareTo(y)
        }
        return 0
    }

    /**
     * Blocking network call — run it on a background thread.
     * Returns the newest `android-v*` release that carries an APK asset, or null if there is none.
     */
    fun fetchLatestAndroidRelease(): AndroidRelease? {
        val arr = JSONArray(httpGet(API_URL))
        var best: AndroidRelease? = null
        for (i in 0 until arr.length()) {
            val rel = arr.optJSONObject(i) ?: continue
            if (rel.optBoolean("draft", false)) continue
            val tag = rel.optString("tag_name", "")
            if (!tag.startsWith(TAG_PREFIX)) continue
            val version = tag.removePrefix(TAG_PREFIX).trim()
            if (version.isEmpty()) continue

            var apkUrl: String? = null
            var apkSize = 0L
            val assets = rel.optJSONArray("assets")
            if (assets != null) {
                for (j in 0 until assets.length()) {
                    val asset = assets.optJSONObject(j) ?: continue
                    val name = asset.optString("name", "")
                    if (!name.endsWith(".apk", ignoreCase = true)) continue
                    val url = asset.optString("browser_download_url", "")
                    if (url.isBlank()) continue
                    val exact = name.equals(APK_NAME, ignoreCase = true)
                    if (exact || apkUrl == null) {
                        apkUrl = url
                        apkSize = asset.optLong("size", 0L)
                    }
                    if (exact) break
                }
            }
            val url = apkUrl ?: continue

            val page = rel.optString("html_url", "").ifBlank { "https://github.com/$REPO/releases/tag/$tag" }
            val candidate = AndroidRelease(version, tag, url, apkSize, page)
            if (best == null || compareVersions(version, best.version) > 0) best = candidate
        }
        return best
    }

    private fun httpGet(url: String): String {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 10_000
            readTimeout = 15_000
            instanceFollowRedirects = true
            setRequestProperty("Accept", "application/vnd.github+json")
            setRequestProperty("X-GitHub-Api-Version", "2022-11-28")
            setRequestProperty("User-Agent", USER_AGENT)
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) throw RuntimeException("GitHub returned HTTP $code")
            return conn.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            conn.disconnect()
        }
    }

    /**
     * Blocking download — run it on a background thread.
     * Saves [AndroidRelease.apkUrl] to cacheDir/updates/Nava-update.apk and reports 0..100.
     */
    fun downloadApk(context: Context, release: AndroidRelease, onProgress: (Int) -> Unit): File {
        val dir = UpdateFileProvider.updateDir(context)
        if (!dir.exists() && !dir.mkdirs()) throw RuntimeException("Could not create the update folder")
        val target = UpdateFileProvider.updateFile(context)
        val part = File(dir, UpdateFileProvider.FILE_NAME + ".part")
        try { if (part.exists()) part.delete() } catch (_: Throwable) {}

        val conn = (URL(release.apkUrl).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 15_000
            readTimeout = 30_000
            instanceFollowRedirects = true
            setRequestProperty("Accept", "application/octet-stream")
            setRequestProperty("User-Agent", USER_AGENT)
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) throw RuntimeException("Download failed (HTTP $code)")
            val total = when {
                conn.contentLengthLong > 0 -> conn.contentLengthLong
                release.apkSize > 0 -> release.apkSize
                else -> -1L
            }
            var written = 0L
            var lastPct = -1
            conn.inputStream.use { input ->
                FileOutputStream(part).use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        written += n
                        if (total > 0) {
                            val pct = ((written * 100L) / total).toInt().coerceIn(0, 100)
                            if (pct != lastPct) {
                                lastPct = pct
                                onProgress(pct)
                            }
                        }
                    }
                    out.flush()
                }
            }
            if (written <= 0L) throw RuntimeException("Downloaded file is empty")
            if (release.apkSize > 0 && written != release.apkSize) {
                throw RuntimeException("Download incomplete ($written of ${release.apkSize} bytes)")
            }
            if (target.exists() && !target.delete()) throw RuntimeException("Could not replace the old update file")
            if (!part.renameTo(target)) throw RuntimeException("Could not save the update file")
            onProgress(100)
            return target
        } catch (t: Throwable) {
            try { if (part.exists()) part.delete() } catch (_: Throwable) {}
            throw t
        } finally {
            conn.disconnect()
        }
    }

    /**
     * Friendly note shown next to an available update: builds signed with the same key install in
     * place; if the old APK came from a build with a different key (e.g. a fresh CI debug key),
     * Android asks for a one-time uninstall first.
     */
    fun signatureHint(context: Context): String = context.getString(R.string.update_signature_hint)

    /** True when Android will let Nava show its package installer (API 26+ needs the user's nod). */
    fun canInstallPackages(context: Context): Boolean = try {
        context.packageManager.canRequestPackageInstalls()
    } catch (t: Throwable) {
        false
    }

    /** Opens the "Install unknown apps" screen for Nava so the user can allow updates. */
    fun openInstallPermissionSettings(context: Context): Boolean {
        try {
            val i = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
            if (context !is Activity) i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(i)
            return true
        } catch (_: Throwable) {
        }
        return try {
            val i = Intent(Settings.ACTION_SECURITY_SETTINGS)
            if (context !is Activity) i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(i)
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Opens Android's package installer for the downloaded APK. Returns false if it could not start. */
    fun launchInstaller(activity: Activity, apk: File): Boolean {
        if (!apk.exists()) return false
        return try {
            val uri = UpdateFileProvider.apkUri(activity)
            val i = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, UpdateFileProvider.MIME_APK)
                clipData = ClipData.newRawUri(UpdateFileProvider.FILE_NAME, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(i)
            true
        } catch (t: Throwable) {
            false
        }
    }

    /** Fallback when the installer cannot start: open the release page in the browser. */
    fun openReleasePage(context: Context, url: String): Boolean {
        return try {
            val i = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            if (context !is Activity) i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(i)
            true
        } catch (t: Throwable) {
            false
        }
    }
}
