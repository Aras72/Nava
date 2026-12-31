package com.nava.tv

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TvUpdaterTest {

    private fun asset(name: String, url: String = "https://github.com/Aras72/Nava/releases/download/x/$name", size: Long = 1234L): JSONObject =
        JSONObject().put("name", name).put("browser_download_url", url).put("size", size)

    private fun release(
        tag: String,
        draft: Boolean = false,
        assets: List<JSONObject> = emptyList()
    ): JSONObject = JSONObject()
        .put("tag_name", tag)
        .put("draft", draft)
        .put("html_url", "https://github.com/Aras72/Nava/releases/tag/$tag")
        .put("assets", JSONArray().also { arr -> assets.forEach { arr.put(it) } })

    private fun array(vararg releases: JSONObject): String = JSONArray().also { arr -> releases.forEach { arr.put(it) } }.toString()

    @Test
    fun compareVersions_ordersSemanticParts() {
        assertTrue(TvUpdater.compareVersions("1.0.1", "1.0.0") > 0)
        assertTrue(TvUpdater.compareVersions("1.0.10", "1.0.9") > 0)
        assertTrue(TvUpdater.compareVersions("1.0.0", "1.0.1") < 0)
        assertEquals(0, TvUpdater.compareVersions("1.0.1", "1.0.1"))
        assertEquals(0, TvUpdater.compareVersions("v1.0.1", "1.0.1"))
        assertEquals(0, TvUpdater.compareVersions("1.0", "1.0.0"))
        assertTrue(TvUpdater.compareVersions("2.0", "1.9.9") > 0)
        assertTrue(TvUpdater.compareVersions("1.0.1", "1.0.1-beta") == 0)
    }

    @Test
    fun expectedApkName_matchesReleaseAssetNaming() {
        assertEquals("NavaTV-v1.0.1.apk", TvUpdater.expectedApkName("1.0.1"))
    }

    @Test
    fun parseLatestRelease_picksHighestTvTagWithApk() {
        val json = array(
            release("v1.8.0", assets = listOf(asset("Nava-v1.8.0.exe"))),
            release("tv-v1.0.0", assets = listOf(asset("NavaTV-v1.0.0.apk"))),
            release("android-v1.1.0", assets = listOf(asset("Nava.apk"))),
            release("tv-v1.0.10", assets = listOf(asset("NavaTV-v1.0.10.apk"), asset("NavaTV-v1.0.10.apk.sha256"))),
            release("tv-v1.0.9", assets = listOf(asset("NavaTV-v1.0.9.apk"))),
            release("models-backup-2026-12", assets = listOf(asset("models.zip")))
        )
        val best = TvUpdater.parseLatestRelease(json)
        assertNotNull(best)
        assertEquals("1.0.10", best!!.version)
        assertEquals("tv-v1.0.10", best.tag)
        assertEquals("NavaTV-v1.0.10.apk", best.apkName)
        assertEquals("https://github.com/Aras72/Nava/releases/download/x/NavaTV-v1.0.10.apk", best.apkUrl)
        assertEquals(1234L, best.apkSize)
        assertEquals("https://github.com/Aras72/Nava/releases/tag/tv-v1.0.10", best.pageUrl)
    }

    @Test
    fun parseLatestRelease_ignoresDraftsAndTagsWithoutApk() {
        val json = array(
            release("tv-v2.0.0", draft = true, assets = listOf(asset("NavaTV-v2.0.0.apk"))),
            release("tv-v1.9.0", assets = listOf(asset("notes.txt"))),
            release("tv-v1.0.1", assets = listOf(asset("NavaTV-v1.0.1.apk")))
        )
        val best = TvUpdater.parseLatestRelease(json)
        assertNotNull(best)
        assertEquals("1.0.1", best!!.version)
    }

    @Test
    fun parseLatestRelease_returnsNullWhenNoTvReleaseExists() {
        val json = array(release("v1.8.0", assets = listOf(asset("Nava.exe"))))
        assertNull(TvUpdater.parseLatestRelease(json))
        assertNull(TvUpdater.parseLatestRelease("[]"))
    }

    @Test
    fun parseLatestRelease_picksExpectedAssetThenFallsBackToAnyNavaTvApk() {
        val json = array(
            release(
                "tv-v1.0.1",
                assets = listOf(
                    asset("NavaTV-v1.0.1.apk.sha256"),
                    asset("Other.apk"),
                    asset("NavaTV-debug.apk", url = "https://example.com/debug.apk")
                )
            )
        )
        val best = TvUpdater.parseLatestRelease(json)
        assertNotNull(best)
        assertEquals("NavaTV-debug.apk", best!!.apkName)
        assertEquals("https://example.com/debug.apk", best.apkUrl)

        val exact = array(
            release(
                "tv-v1.0.1",
                assets = listOf(
                    asset("NavaTV-debug.apk", url = "https://example.com/debug.apk"),
                    asset("NavaTV-v1.0.1.apk", url = "https://example.com/exact.apk", size = 99L)
                )
            )
        )
        val picked = TvUpdater.parseLatestRelease(exact)!!
        assertEquals("NavaTV-v1.0.1.apk", picked.apkName)
        assertEquals("https://example.com/exact.apk", picked.apkUrl)
        assertEquals(99L, picked.apkSize)
    }

    @Test
    fun parseLatestRelease_acceptsTheWorkflowPlainNavaTvApkAsset() {
        val json = array(
            release(
                "tv-v1.0.1",
                assets = listOf(
                    asset("NavaTV.apk", url = "https://example.com/NavaTV.apk", size = 777L),
                    asset("NavaTV.apk.sha256", url = "https://example.com/NavaTV.apk.sha256")
                )
            )
        )
        val best = TvUpdater.parseLatestRelease(json)!!
        assertEquals("1.0.1", best.version)
        assertEquals("NavaTV.apk", best.apkName)
        assertEquals("https://example.com/NavaTV.apk", best.apkUrl)
        assertEquals(777L, best.apkSize)
    }

    @Test
    fun parseLatestRelease_ignoresOtherAppsAndNonApkAssets() {
        val json = array(
            release("tv-v1.0.1", assets = listOf(asset("Other.apk"), asset("NavaTV.apk.sha256")))
        )
        assertNull(TvUpdater.parseLatestRelease(json))
    }

    @Test
    fun httpFailure_explainsPrivateRepositoryHonestly() {
        val f404 = TvUpdater.httpFailure(404)
        assertEquals(TvUpdater.MSG_PRIVATE, f404.message)
        assertTrue(f404.message.contains("private", ignoreCase = true))
        assertTrue(f404.message.contains("manually", ignoreCase = true))

        val f403 = TvUpdater.httpFailure(403)
        assertEquals(TvUpdater.MSG_RATE_LIMIT, f403.message)

        val f500 = TvUpdater.httpFailure(500)
        assertTrue(f500.message.contains("500"))
    }
}
