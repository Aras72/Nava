package com.nava.tv

import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HtmlTemplateTest {

    private fun sliceArrayAt(html: String, marker: String): String? {
        val m = html.indexOf(marker)
        if (m < 0) return null
        val start = html.indexOf('[', m)
        if (start < 0) return null
        var depth = 0
        var inStr = false
        var esc = false
        var i = start
        while (i < html.length) {
            val c = html[i]
            if (inStr) {
                if (esc) esc = false
                else if (c == '\\') esc = true
                else if (c == '"') inStr = false
            } else {
                when (c) {
                    '"' -> inStr = true
                    '[' -> depth++
                    ']' -> {
                        depth--
                        if (depth == 0) return html.substring(start, i + 1)
                    }
                }
            }
            i++
        }
        return null
    }

    @Test
    fun buildPlayerHtml_replacesAllPlaceholdersAndEncodesCues() {
        val tricky = "سلام \"دنیا\" </script> \\ خط"
        val cues = listOf(
            YouTubeCaptions.Cue(0, 1500, tricky, "Hello \"world\" </script> \\ line"),
            YouTubeCaptions.Cue(1500, 3000, "دومی", "Second")
        )
        val html = YouTubeCaptions.buildPlayerHtml(
            "dQw4w9WgXcQ", "My Video <title>", cues, "fa", "en", nativeBridge = true
        )
        // every template placeholder was replaced (the JS itself uses window.__nava* names)
        for (ph in listOf("__FONT_CSS__", "__VIDEO_ID__", "__TARGET__", "__ORIG_LANG__", "__NATIVE_ATTR__", "__NATIVE_JS__", "__RTL__", "__CUES__", "__TITLE__", "__EXTRA_CONTROLS__")) {
            assertFalse("placeholder left: $ph", html.contains(ph))
        }
        // TV player specifics
        assertTrue(html.contains("window.__navaPlayPause"))
        assertTrue(html.contains("window.__navaSeek"))
        assertTrue(html.contains("window.__navaPause"))
        assertTrue(html.contains("controls:0"))
        assertTrue(html.contains("disablekb:1"))
        assertTrue(html.contains("origin:window.location.origin"))
        assertTrue(html.contains("NavaBridge.onCue"))
        assertTrue(html.contains("NavaBridge.onState"))
        assertTrue(html.contains("videoId:\"dQw4w9WgXcQ\""))
        assertTrue(html.contains("native:true"))
        assertTrue(html.contains("rtl:true"))
        assertTrue(html.contains("url('/font.ttf')"))
        // raw "</script>" from data must not break out of the script block
        assertFalse(html.contains("</script> \\ خط"))
        assertTrue(html.contains("\\u003c/script\\u003e"))

        // the embedded cues array is valid JSON and round-trips the tricky text
        val arrJson = sliceArrayAt(html, "cues:")
        assertTrue(arrJson != null)
        val arr = JSONArray(arrJson!!)
        assertEquals(2, arr.length())
        assertEquals(tricky, arr.getJSONObject(0).getString("t"))
        assertEquals("Hello \"world\" </script> \\ line", arr.getJSONObject(0).getString("o"))
        assertEquals(0L, arr.getJSONObject(0).getLong("s"))
        assertEquals(1500L, arr.getJSONObject(0).getLong("e"))
        assertEquals("دومی", arr.getJSONObject(1).getString("t"))
    }

    @Test
    fun buildPlayerHtml_rtlFlagOnlyForPersianTarget() {
        val cues = listOf(YouTubeCaptions.Cue(0, 1000, "Hello", "Hello"))
        val en = YouTubeCaptions.buildPlayerHtml("dQw4w9WgXcQ", "T", cues, "en", "en", true)
        assertTrue(en.contains("rtl:false"))
        val tr = YouTubeCaptions.buildPlayerHtml("dQw4w9WgXcQ", "T", cues, "tr", "en", true)
        assertTrue(tr.contains("rtl:false"))
        val fa = YouTubeCaptions.buildPlayerHtml("dQw4w9WgXcQ", "T", cues, "fa", "en", true)
        assertTrue(fa.contains("rtl:true"))
    }

    @Test
    fun mobilePage_hasCompleteScriptAndNoLeftoverPlaceholders() {
        val html = QrWebPage.buildMobileHtml("AI PONT", "fa")
        assertFalse(html.contains("__TV_NAME__"))
        assertFalse(html.contains("__SEL_FA__"))
        assertFalse(html.contains("__LANG__"))
        assertTrue(html.contains("fetch('/send'"))
        assertTrue(html.contains("</html>"))
        assertEquals(1, Regex("<script>").findAll(html).count())
        assertEquals(1, Regex("</script>").findAll(html).count())
    }
}
