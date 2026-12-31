package com.nava.tv

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OnlineTranslatorTest {

    @Test
    fun parseGtx_concatenatesChunks() {
        val body = """[[["سلام ","Hello "],["دنیا","world"]],null,"en",null,null,null,1]"""
        assertEquals("سلام دنیا", OnlineTranslator.parseGtx(body))
        assertEquals("سلام", OnlineTranslator.parseGtx("""[[["سلام","hi",null,null,10]],null,"en"]"""))
        assertNull(OnlineTranslator.parseGtx("not json"))
        assertNull(OnlineTranslator.parseGtx("""{"error":"x"}"""))
        assertNull(OnlineTranslator.parseGtx("""[[["",""]]]"""))
    }

    @Test
    fun parseDict_readsPairsAndFlatStrings() {
        assertEquals("سلام", OnlineTranslator.parseDict("""[["سلام","en"]]"""))
        assertEquals("سلام", OnlineTranslator.parseDict("""["سلام"]"""))
        assertEquals("سلامدنیا", OnlineTranslator.parseDict("""[["سلام","en"],["دنیا","en"]]"""))
        assertNull(OnlineTranslator.parseDict("""{"x":1}"""))
    }

    @Test
    fun parseMyMemory_acceptsGoodAndRejectsWarnings() {
        assertEquals(
            "سلام دنیا",
            OnlineTranslator.parseMyMemory("""{"responseData":{"translatedText":"سلام دنیا"},"responseStatus":200}""")
        )
        assertEquals(
            "سلام",
            OnlineTranslator.parseMyMemory("""{"responseData":{"translatedText":"سلام"},"responseStatus":"200"}""")
        )
        assertNull(
            OnlineTranslator.parseMyMemory(
                """{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY"},"responseStatus":200}"""
            )
        )
        assertNull(
            OnlineTranslator.parseMyMemory("""{"responseData":{"translatedText":"سلام"},"responseStatus":403}""")
        )
        assertNull(
            OnlineTranslator.parseMyMemory("""{"responseData":{"translatedText":"PLEASE SELECT TWO DISTINCT LANGUAGES"},"responseStatus":200}""")
        )
    }

    @Test
    fun parseLingva_readsTranslationAndRejectsErrors() {
        assertEquals("سلام", OnlineTranslator.parseLingva("""{"translation":"سلام"}"""))
        assertNull(OnlineTranslator.parseLingva("""{"error":"bad request"}"""))
        assertNull(OnlineTranslator.parseLingva("""{"translation":""}"""))
        assertNull(OnlineTranslator.parseLingva("garbage"))
    }

    @Test
    fun parseGemini_skipsThoughtPartsAndRejectsErrorPayload() {
        val ok = """
            {"candidates":[{"content":{"parts":[
              {"text":"internal reasoning","thought":true},
              {"text":"سلام دنیا"}
            ]},"role":"model"}],"modelVersion":"gemini-3.5-flash-lite"}
        """.trimIndent()
        assertEquals("سلام دنیا", OnlineTranslator.parseGemini(ok))
        assertNull(OnlineTranslator.parseGemini("""{"error":{"code":400,"message":"bad key"}}"""))
        assertNull(OnlineTranslator.parseGemini("""{"candidates":[]}"""))
        assertNull(OnlineTranslator.parseGemini("not json"))
    }

    @Test
    fun cleanGeminiOutput_stripsFencesAndQuotes() {
        assertEquals("سلام", OnlineTranslator.cleanGeminiOutput("```text\nسلام\n```"))
        assertEquals("سلام", OnlineTranslator.cleanGeminiOutput("\"سلام\""))
        assertEquals("سلام", OnlineTranslator.cleanGeminiOutput("«سلام»"))
        assertEquals("سلام", OnlineTranslator.cleanGeminiOutput("  سلام  "))
        assertEquals("\"a\" و \"b\"", OnlineTranslator.cleanGeminiOutput("\"a\" و \"b\""))
    }

    @Test
    fun parseJsonStringArray_toleratesFencesAndProse() {
        assertEquals(listOf("a", "b"), OnlineTranslator.parseJsonStringArray("```json\n[\"a\",\"b\"]\n```"))
        assertEquals(listOf("x"), OnlineTranslator.parseJsonStringArray("Here you go: [\"x\"]"))
        assertEquals(listOf("سلام", "دنیا"), OnlineTranslator.parseJsonStringArray("[\" سلام \",\"دنیا\"]"))
        assertNull(OnlineTranslator.parseJsonStringArray("[1,2]"))
        assertNull(OnlineTranslator.parseJsonStringArray("no array here"))
    }

    @Test
    fun buildGeminiBody_isValidJsonWithPromptAndLine() {
        val body = OnlineTranslator.buildGeminiBody("Hello world", "en", "fa")
        val json = body.toString()
        val o = JSONObject(json)
        val sys = o.getJSONObject("systemInstruction").getJSONArray("parts").getJSONObject(0).getString("text")
        assertTrue(sys.contains("Persian (Farsi)"))
        assertTrue(sys.contains("English"))
        assertTrue(sys.contains("Output ONLY"))
        val user = o.getJSONArray("contents").getJSONObject(0).getJSONArray("parts").getJSONObject(0).getString("text")
        assertEquals("Line: Hello world", user)
    }

    @Test
    fun buildGeminiBatchBody_listsNumberedLinesAndAsksForJsonArray() {
        val body = OnlineTranslator.buildGeminiBatchBody(listOf("one", "two"), "en", "tr")
        val o = JSONObject(body.toString())
        val sys = o.getJSONObject("systemInstruction").getJSONArray("parts").getJSONObject(0).getString("text")
        assertTrue(sys.contains("JSON array of exactly 2 strings"))
        assertTrue(sys.contains("Turkish"))
        val user = o.getJSONArray("contents").getJSONObject(0).getJSONArray("parts").getJSONObject(0).getString("text")
        assertEquals("Lines:\n1. one\n2. two", user)
    }

    @Test
    fun normalizeLang_andUrlEncode() {
        assertEquals("fa", OnlineTranslator.normalizeLang("fa-IR"))
        assertNull(OnlineTranslator.normalizeLang("de"))
        assertEquals(
            "%D8%B3%D9%84%D8%A7%D9%85%20%D8%AF%D9%86%DB%8C%D8%A7",
            Net.urlEncode("سلام دنیا")
        )
        assertEquals("Hello%20world%21", Net.urlEncode("Hello world!"))
    }
}
