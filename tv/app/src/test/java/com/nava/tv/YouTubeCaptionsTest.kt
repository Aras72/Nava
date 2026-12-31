package com.nava.tv

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class YouTubeCaptionsTest {

    @Test
    fun extractVideoId_acceptsAllCommonLinkShapes() {
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube.com/watch?v=dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://youtu.be/dQw4w9WgXcQ?si=abc"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://m.youtube.com/watch?v=dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://music.youtube.com/watch?v=dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube.com/shorts/dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube.com/live/dQw4w9WgXcQ?feature=share"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube.com/embed/dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("dQw4w9WgXcQ"))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId("  \"https://youtu.be/dQw4w9WgXcQ\".  "))
    }

    @Test
    fun extractVideoId_extractsFromSharedText() {
        val shared = "Check this out: https://youtu.be/dQw4w9WgXcQ — amazing!"
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoId(shared))
        assertEquals("https://youtu.be/dQw4w9WgXcQ", YouTubeCaptions.findFirstVideoUrl(shared))
        // shared text with another URL first still finds the YouTube link
        val double = "Docs: https://example.com/page and video: https://youtu.be/dQw4w9WgXcQ"
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoIdFromText(double))
        assertNull(YouTubeCaptions.extractVideoId(double))
        assertEquals("dQw4w9WgXcQ", YouTubeCaptions.extractVideoIdFromText("dQw4w9WgXcQ"))
        assertNull(YouTubeCaptions.extractVideoIdFromText("https://example.com/page"))
    }

    @Test
    fun extractVideoId_rejectsInvalidInput() {
        assertNull(YouTubeCaptions.extractVideoId(""))
        assertNull(YouTubeCaptions.extractVideoId("hello world"))
        assertNull(YouTubeCaptions.extractVideoId("https://example.com/watch?v=dQw4w9WgXcQ"))
        assertNull(YouTubeCaptions.extractVideoId("https://www.youtube.com/watch?v=short"))
        assertNull(YouTubeCaptions.extractVideoId("https://www.youtube.com/watch?list=PL123"))
        assertNull(YouTubeCaptions.extractVideoId("https://www.youtube.com/"))
    }

    @Test
    fun normalizeLang_supportsFaEnTr() {
        assertEquals("fa", YouTubeCaptions.normalizeLang("fa-IR"))
        assertEquals("en", YouTubeCaptions.normalizeLang("EN_us"))
        assertEquals("tr", YouTubeCaptions.normalizeLang("tr"))
        assertNull(YouTubeCaptions.normalizeLang("de"))
        assertNull(YouTubeCaptions.normalizeLang(""))
    }

    @Test
    fun parseJson3_readsSegmentsCleansTextAndSorts() {
        val body = """
            {"wireMagic":"pb3","events":[
              {"tStartMs":2000,"dDurationMs":1000,"segs":[{"utf8":"Bye &amp; bye"}]},
              {"tStartMs":0,"dDurationMs":1500,"segs":[{"utf8":"Hello "},{"utf8":"<b>world</b>"}]},
              {"tStartMs":500,"dDurationMs":500,"segs":[{"utf8":"   "}]}
            ]}
        """.trimIndent()
        val cues = YouTubeCaptions.parseJson3(body)
        assertEquals(2, cues.size)
        assertEquals(0L, cues[0].startMs)
        assertEquals(1500L, cues[0].endMs)
        assertEquals("Hello world", cues[0].text)
        assertEquals(2000L, cues[1].startMs)
        assertEquals("Bye & bye", cues[1].text)
    }

    @Test
    fun parseXml_supportsClassicAndSrv3Formats() {
        val classic = """
            <transcript>
              <text start="1.5" dur="2.0">Hello &amp; hi</text>
              <text start="5" dur="1.5">Second</text>
            </transcript>
        """.trimIndent()
        val a = YouTubeCaptions.parseXml(classic)
        assertEquals(2, a.size)
        assertEquals(1500L, a[0].startMs)
        assertEquals(3500L, a[0].endMs)
        assertEquals("Hello & hi", a[0].text)
        assertEquals(5000L, a[1].startMs)
        assertEquals("Second", a[1].text)

        val srv3 = """
            <timedtext format="3"><body>
              <p t="1000" d="2000"><s>Hi</s><s> there</s></p>
              <p t="4000" d="1500">Alone</p>
            </body></timedtext>
        """.trimIndent()
        val b = YouTubeCaptions.parseXml(srv3)
        assertEquals(2, b.size)
        assertEquals(1000L, b[0].startMs)
        assertEquals(3000L, b[0].endMs)
        assertEquals("Hi there", b[0].text)
        assertEquals(4000L, b[1].startMs)
        assertEquals("Alone", b[1].text)
    }

    @Test
    fun mergeCues_joinsShortFragmentsIntoReadableSentences() {
        val raw = listOf(
            YouTubeCaptions.RawCue(0, 700, "Hello"),
            YouTubeCaptions.RawCue(800, 1800, "world"),
            YouTubeCaptions.RawCue(1900, 2600, "this is"),
            YouTubeCaptions.RawCue(2700, 4200, "a test.")
        )
        val merged = YouTubeCaptions.mergeCues(raw)
        assertEquals(1, merged.size)
        assertEquals(0L, merged[0].startMs)
        assertEquals(4200L, merged[0].endMs)
        assertEquals("Hello world this is a test.", merged[0].text)
        assertEquals("Hello world this is a test.", merged[0].original)
    }

    @Test
    fun mergeCues_breaksOnSentenceEndAndLongGaps() {
        val raw = listOf(
            YouTubeCaptions.RawCue(0, 2000, "First sentence."),
            YouTubeCaptions.RawCue(2100, 3000, "Next one"),
            YouTubeCaptions.RawCue(5000, 6000, "After a long gap.")
        )
        val merged = YouTubeCaptions.mergeCues(raw)
        assertEquals(3, merged.size)
        assertEquals("First sentence.", merged[0].text)
        assertEquals("Next one", merged[1].text)
        assertEquals("After a long gap.", merged[2].text)
    }

    @Test
    fun mergeCues_respectsMaxDurationAndCharsAndNeverOverlaps() {
        val long = "x".repeat(60)
        val raw = listOf(
            YouTubeCaptions.RawCue(0, 1800, long),
            YouTubeCaptions.RawCue(1800, 3600, long),
            YouTubeCaptions.RawCue(3600, 5200, "tail")
        )
        val merged = YouTubeCaptions.mergeCues(raw)
        // 60+1+60 = 121 chars > 85, so the two long lines can never merge.
        assertTrue(merged.size >= 2)
        for (i in 0 until merged.size) {
            assertTrue(merged[i].endMs > merged[i].startMs)
            if (i < merged.size - 1) assertTrue(merged[i].endMs <= merged[i + 1].startMs)
        }

        val overlap = listOf(
            YouTubeCaptions.RawCue(0, 3000, "First line."),
            YouTubeCaptions.RawCue(1000, 2000, "Late fragment")
        )
        val fixed = YouTubeCaptions.mergeCues(overlap)
        assertEquals(2, fixed.size)
        assertTrue(fixed[0].endMs <= fixed[1].startMs)
        assertEquals(1000L, fixed[0].endMs)
    }

    @Test
    fun formatSrt_producesValidSrt() {
        val cues = listOf(
            YouTubeCaptions.Cue(0, 1500, "سلام دنیا", "Hello world"),
            YouTubeCaptions.Cue(61_000, 63_250, "Second line", "Original")
        )
        val srt = YouTubeCaptions.formatSrt(cues)
        val expected = "1\n00:00:00,000 --> 00:00:01,500\nسلام دنیا\n\n" +
            "2\n00:01:01,000 --> 00:01:03,250\nSecond line\n\n"
        assertEquals(expected, srt)
    }

    @Test
    fun parsePlayerResponse_andPickTrack_preferManualTargetThenEnglish() {
        val json = """
            {"videoDetails":{"title":"Test Video"},
             "playabilityStatus":{"status":"OK"},
             "captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[
               {"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=en&kind=asr","languageCode":"en","kind":"asr","name":{"simpleText":"English (auto)"}},
               {"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=fa","languageCode":"fa","name":{"runs":[{"text":"Persian"}]}},
               {"baseUrl":"https://www.youtube.com/api/timedtext?v=1&lang=en","languageCode":"en","name":{"simpleText":"English"}}
             ]}}}
        """.trimIndent()
        val info = YouTubeCaptions.parsePlayerResponse(json)
        assertTrue(info != null)
        assertEquals("Test Video", info!!.title)
        assertEquals("OK", info.status)
        assertEquals(3, info.tracks.size)
        assertEquals("Persian", info.tracks[1].name)
        assertTrue(info.tracks[0].isAuto)

        assertEquals(Pair(1, true), YouTubeCaptions.pickTrack(info.tracks, "fa"))
        // manual English wins over the auto-generated English track
        assertEquals(Pair(2, true), YouTubeCaptions.pickTrack(info.tracks, "en"))
        // no Turkish track → manual English is the source to translate from
        assertEquals(Pair(2, false), YouTubeCaptions.pickTrack(info.tracks, "tr"))
        assertNull(YouTubeCaptions.pickTrack(emptyList(), "fa"))
    }

    @Test
    fun extractYtInitialPlayerResponse_handlesBracesInsideStrings() {
        val html = """
            <html><script>var ytInitialPlayerResponse = {"a":{"b":"} not the end"},"c":1}; var after = 2;</script></html>
        """.trimIndent()
        val obj = YouTubeCaptions.extractYtInitialPlayerResponse(html)
        assertTrue(obj != null)
        val parsed = JSONObject(obj!!)
        assertEquals(1, parsed.getInt("c"))
        assertEquals("} not the end", parsed.getJSONObject("a").getString("b"))
    }
}
