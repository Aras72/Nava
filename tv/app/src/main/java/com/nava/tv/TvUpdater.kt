package com.nava.tv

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

/** One published Nava TV build on GitHub Releases (tag `tv-vX.Y.Z`). */
data class TvRelease(
    val version: String,
    val tag: String,
    val apkUrl: String,
    val apkName: String,
    val apkSize: Long,
    val pageUrl: String
)

sealed class TvUpdateCheck {
    object UpToDate : TvUpdateCheck()
    data class Available(val release: TvRelease) : TvUpdateCheck()
    data class Failed(val message: String) : TvUpdateCheck()
}

class TvDownloadCancelled : RuntimeException("Download cancelled")

/**
 * Dependency-free in-app updater for Nava TV.
 *
 * Reads GitHub Releases for Aras72/Nava, keeps only non-draft `tv-v*` tags (Windows `v*`,
 * `android-v*` and `models-backup-*` releases are ignored), picks the highest version carrying a
 * `NavaTV-*.apk` asset, compares it with the installed version and — when newer — downloads the
 * APK into cacheDir/updates and hands it to Android's package installer via [TvUpdateFileProvider].
 *
 * Honest privacy handling: while Aras72/Nava is a private repository the unauthenticated GitHub
 * API answers HTTP 404. That is reported plainly to the user instead of pretending to be offline.
 */
object TvUpdater {

    const val REPO = "Aras72/Nava"
    const val TAG_PREFIX = "tv-v"
    /** Matches both `NavaTV-v1.0.1.apk` and the workflow's `NavaTV.apk` upload. */
    const val APK_PREFIX = "NavaTV"
    const val PLAIN_APK_NAME = "NavaTV.apk"
    const val RELEASES_PAGE = "https://github.com/$REPO/releases"
    private const val API_URL = "https://api.github.com/repos/$REPO/releases?per_page=30"
    private const val USER_AGENT = "Nava-TV-Update"

    const val MSG_PRIVATE =
        "Repository is private — update check works once Aras72/Nava is made public, or install the APK manually from GitHub Releases."
    const val MSG_RATE_LIMIT =
        "GitHub rate limit reached — try again in a little while, or install the APK manually from GitHub Releases."
    const val MSG_OFFLINE =
        "Couldn't reach GitHub — check the TV's internet connection (or the proxy in Settings) and try again."
    const val MSG_BAD_RESPONSE =
        "GitHub sent an unexpected response — try again later, or install the APK manually from GitHub Releases."
    const val MSG_NO_RELEASE =
        "No Nava TV release was found on GitHub yet."

    fun httpFailure(code: Int): TvUpdateCheck.Failed = when (code) {
        404 -> TvUpdateCheck.Failed(MSG_PRIVATE)
        403, 429 -> TvUpdateCheck.Failed(MSG_RATE_LIMIT)
        else -> TvUpdateCheck.Failed("GitHub returned HTTP $code — try again later.")
    }

    fun currentVersion(context: Context): String = try {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: BuildConfig.VERSION_NAME
    } catch (_: Throwable) {
        BuildConfig.VERSION_NAME
    }

    /** "1.2.3" -> [1, 2, 3]; tolerant of a leading v, suffixes like "-beta" and missing parts. */
    fun parts(version: String): List<Int> {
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

    /** Preferred asset name for a version: `NavaTV-v<version>.apk`. */
    fun expectedApkName(version: String): String = "$APK_PREFIX-v$version.apk"

    /**
     * Parses the GitHub `/releases` JSON array and returns the newest non-draft `tv-v*` release
     * that carries a `NavaTV-*.apk` asset, or null when there is none. Pure (no network, no
     * Android APIs) so it is unit-tested directly.
     */
    fun parseLatestRelease(json: String): TvRelease? {
        val arr = JSONArray(json)
        var best: TvRelease? = null
        for (i in 0 until arr.length()) {
            val rel = arr.optJSONObject(i) ?: continue
            if (rel.optBoolean("draft", false)) continue
            val tag = rel.optString("tag_name", "").trim()
            if (!tag.startsWith(TAG_PREFIX, ignoreCase = true)) continue
            val version = tag.substring(TAG_PREFIX.length).trim()
            if (version.isEmpty()) continue

            val preferred = expectedApkName(version)
            var apkUrl: String? = null
            var apkName = ""
            var apkSize = 0L
            var plainUrl: String? = null
            var plainSize = 0L
            var fallbackUrl: String? = null
            var fallbackName = ""
            var fallbackSize = 0L
            val assets = rel.optJSONArray("assets")
            if (assets != null) {
                for (j in 0 until assets.length()) {
                    val asset = assets.optJSONObject(j) ?: continue
                    val name = asset.optString("name", "").trim()
                    if (!name.endsWith(".apk", ignoreCase = true)) continue
                    if (!name.startsWith(APK_PREFIX, ignoreCase = true)) continue
                    val url = asset.optString("browser_download_url", "").trim()
                    if (url.isEmpty()) continue
                    val size = asset.optLong("size", 0L)
                    if (name.equals(preferred, ignoreCase = true)) {
                        apkUrl = url
                        apkName = name
                        apkSize = size
                        break
                    }
                    if (plainUrl == null && name.equals(PLAIN_APK_NAME, ignoreCase = true)) {
                        plainUrl = url
                        plainSize = size
                    }
                    if (fallbackUrl == null) {
                        fallbackUrl = url
                        fallbackName = name
                        fallbackSize = size
                    }
                }
            }
            if (apkUrl == null && plainUrl != null) {
                apkUrl = plainUrl
                apkName = PLAIN_APK_NAME
                apkSize = plainSize
            }
            if (apkUrl == null && fallbackUrl != null) {
                apkUrl = fallbackUrl
                apkName = fallbackName
                apkSize = fallbackSize
            }
            val url = apkUrl ?: continue

            val page = rel.optString("html_url", "").trim()
                .ifEmpty { "https://github.com/$REPO/releases/tag/$tag" }
            val candidate = TvRelease(version, tag, url, apkName, apkSize, page)
            if (best == null || compareVersions(version, best.version) > 0) best = candidate
        }
        return best
    }

    /**
     * Blocking check — run on a background thread. Routes through the optional proxy in [Net].
     */
    fun checkForUpdate(currentVersion: String): TvUpdateCheck {
        val res = try {
            Net.request(
                API_URL,
                "GET",
                mapOf(
                    "Accept" to "application/vnd.github+json",
                    "X-GitHub-Api-Version" to "2022-11-28",
                    "User-Agent" to USER_AGENT
                ),
                null,
                connectMs = 10_000,
                readMs = 15_000,
                maxBody = 3 * 1024 * 1024
            )
        } catch (_: Throwable) {
            return TvUpdateCheck.Failed(MSG_OFFLINE)
        }
        if (res.code !in 200..299) return httpFailure(res.code)
        val release = try {
            parseLatestRelease(res.text)
        } catch (_: Throwable) {
            return TvUpdateCheck.Failed(MSG_BAD_RESPONSE)
        } ?: return TvUpdateCheck.Failed(MSG_NO_RELEASE)
        return if (compareVersions(release.version, currentVersion) > 0) {
            TvUpdateCheck.Available(release)
        } else {
            TvUpdateCheck.UpToDate
        }
    }

    /**
     * Blocking download — run on a background thread. Streams the APK into cacheDir/updates and
     * reports progress 0..100. Throws [TvDownloadCancelled] when [isCancelled] turns true.
     */
    fun downloadApk(
        context: Context,
        release: TvRelease,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int) -> Unit
    ): File {
        val dir = TvUpdateFileProvider.updateDir(context)
        if (!dir.exists() && !dir.mkdirs()) throw RuntimeException("Could not create the update folder")
        val target = TvUpdateFileProvider.updateFile(context)
        val part = File(dir, TvUpdateFileProvider.FILE_NAME + ".part")
        try {
            if (part.exists()) part.delete()
        } catch (_: Throwable) {
        }

        val proxy = Net.proxy
        val raw = URL(release.apkUrl)
        val conn = (if (proxy != null) raw.openConnection(proxy.toJavaProxy()) else raw.openConnection()) as HttpURLConnection
        conn.requestMethod = "GET"
        conn.connectTimeout = 15_000
        conn.readTimeout = 30_000
        conn.instanceFollowRedirects = true
        conn.setRequestProperty("Accept", "application/octet-stream")
        conn.setRequestProperty("User-Agent", USER_AGENT)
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
                        if (isCancelled()) throw TvDownloadCancelled()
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
            try {
                if (part.exists()) part.delete()
            } catch (_: Throwable) {
            }
            throw t
        } finally {
            conn.disconnect()
        }
    }

    /** True when Android will let Nava TV show its package installer (API 26+ needs the user's nod). */
    fun canInstallPackages(context: Context): Boolean = try {
        if (Build.VERSION.SDK_INT >= 26) context.packageManager.canRequestPackageInstalls() else true
    } catch (_: Throwable) {
        true
    }

    /** Opens the "Install unknown apps" screen for Nava TV so the user can allow updates. */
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
            val uri = TvUpdateFileProvider.apkUri(activity)
            val i = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, TvUpdateFileProvider.MIME_APK)
                clipData = ClipData.newRawUri(TvUpdateFileProvider.FILE_NAME, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(i)
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Fallback when the installer cannot start: open the releases page in the browser. */
    fun openReleasePage(context: Context, url: String): Boolean = try {
        val i = Intent(Intent.ACTION_VIEW, Uri.parse(url))
        if (context !is Activity) i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(i)
        true
    } catch (_: Throwable) {
        false
    }
}
