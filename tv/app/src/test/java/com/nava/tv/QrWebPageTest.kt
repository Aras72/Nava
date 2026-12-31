package com.nava.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.CopyOnWriteArrayList

class QrWebPageTest {

    @Test
    fun parseSendBody_readsJson() {
        val req = QrWebPage.parseSendBody(
            """{"url":"https://youtu.be/dQw4w9WgXcQ","lang":"EN"}""",
            "application/json; charset=utf-8"
        )
        assertNotNull(req)
        assertEquals("https://youtu.be/dQw4w9WgXcQ", req!!.url)
        assertEquals("en", req.lang)
    }

    @Test
    fun parseSendBody_readsJsonWithTextKeyAndUnknownLang() {
        val req = QrWebPage.parseSendBody("""{"text":" https://www.youtube.com/watch?v=dQw4w9WgXcQ ","lang":"de"}""", "application/json")
        assertNotNull(req)
        assertEquals("https://www.youtube.com/watch?v=dQw4w9WgXcQ", req!!.url)
        assertNull(req.lang)
    }

    @Test
    fun parseSendBody_readsFormUrlEncoded() {
        val body = "url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ&lang=fa"
        val req = QrWebPage.parseSendBody(body, "application/x-www-form-urlencoded")
        assertNotNull(req)
        assertEquals("https://www.youtube.com/watch?v=dQw4w9WgXcQ", req!!.url)
        assertEquals("fa", req.lang)
    }

    @Test
    fun parseSendBody_readsSharedTextFromForm() {
        val body = "text=Check+this+out+https%3A%2F%2Fyoutu.be%2FdQw4w9WgXcQ&lang=tr"
        val req = QrWebPage.parseSendBody(body, "application/x-www-form-urlencoded")
        assertNotNull(req)
        assertEquals("Check this out https://youtu.be/dQw4w9WgXcQ", req!!.url)
        assertEquals("tr", req.lang)
    }

    @Test
    fun parseSendBody_returnsNullForMissingOrBrokenBodies() {
        assertNull(QrWebPage.parseSendBody("", "application/json"))
        assertNull(QrWebPage.parseSendBody("{}", "application/json"))
        assertNull(QrWebPage.parseSendBody("not-json", "application/json"))
        assertNull(QrWebPage.parseSendBody("lang=fa", "application/x-www-form-urlencoded"))
        assertNull(QrWebPage.parseSendBody("url=", "application/x-www-form-urlencoded"))
    }

    @Test
    fun validate_acceptsRealLinksAndRejectsOthers() {
        assertNull(QrWebPage.validate(QrSendRequest("https://youtu.be/dQw4w9WgXcQ", "fa")))
        assertNull(QrWebPage.validate(QrSendRequest("Watch this https://www.youtube.com/watch?v=dQw4w9WgXcQ now", null)))
        assertNotNull(QrWebPage.validate(QrSendRequest("https://example.com/hello", "fa")))
        assertNotNull(QrWebPage.validate(QrSendRequest("hello", "fa")))
        assertNotNull(QrWebPage.validate(QrSendRequest("   ", "fa")))
        // link in shared text with an invalid extra URL first still resolves the YouTube link
        assertNull(QrWebPage.validate(QrSendRequest("https://example.com/x https://youtu.be/dQw4w9WgXcQ", null)))
    }

    @Test
    fun buildMobileHtml_containsFormAndSelectedLanguage() {
        val html = QrWebPage.buildMobileHtml("AI <PONT>", "en")
        assertTrue(html.contains("AI &lt;PONT&gt;"))
        assertTrue(html.contains("/send"))
        assertTrue(html.contains("""data-lang="en" class="on">English"""))
        assertTrue(html.contains("""data-lang="fa">فارسی"""))
        assertTrue(html.contains("var lang='en'"))
        // invalid default language falls back to Persian
        val html2 = QrWebPage.buildMobileHtml("TV", "xx")
        assertTrue(html2.contains("var lang='fa'"))
    }

    @Test
    fun server_servesPageAndAcceptsSendOverHttp() {
        val received = CopyOnWriteArrayList<QrSendRequest>()
        val server = QrSendServer(
            preferredPort = 0,
            htmlProvider = { "<html><body>nava-tv-page</body></html>" },
            onSend = { req ->
                received.add(req)
                "{\"ok\":true,\"videoId\":\"dQw4w9WgXcQ\"}"
            }
        )
        val port = server.start()
        try {
            assertTrue(port > 0)

            // GET /
            val get = (URL("http://127.0.0.1:$port/").openConnection() as HttpURLConnection).apply {
                connectTimeout = 4000
                readTimeout = 4000
            }
            assertEquals(200, get.responseCode)
            assertTrue(get.inputStream.bufferedReader().readText().contains("nava-tv-page"))
            get.disconnect()

            // POST /send (JSON)
            val post = (URL("http://127.0.0.1:$port/send").openConnection() as HttpURLConnection).apply {
                connectTimeout = 4000
                readTimeout = 4000
                requestMethod = "POST"
                doOutput = true
                setRequestProperty("Content-Type", "application/json")
            }
            post.outputStream.use { it.write("""{"url":"https://youtu.be/dQw4w9WgXcQ","lang":"fa"}""".toByteArray(Charsets.UTF_8)) }
            assertEquals(200, post.responseCode)
            val postBody = post.inputStream.bufferedReader().readText()
            assertTrue(postBody.contains("\"ok\":true"))
            post.disconnect()
            assertEquals(1, received.size)
            assertEquals("https://youtu.be/dQw4w9WgXcQ", received[0].url)
            assertEquals("fa", received[0].lang)

            // POST /send (form, invalid link) → 400 with error JSON, handler not called
            val bad = (URL("http://127.0.0.1:$port/send").openConnection() as HttpURLConnection).apply {
                connectTimeout = 4000
                readTimeout = 4000
                requestMethod = "POST"
                doOutput = true
                setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
            }
            bad.outputStream.use { it.write("url=not-a-link&lang=fa".toByteArray(Charsets.UTF_8)) }
            assertEquals(400, bad.responseCode)
            val badBody = bad.errorStream.bufferedReader().readText()
            assertTrue(badBody.contains("\"ok\":false"))
            bad.disconnect()
            assertEquals(1, received.size)

            // GET /health
            val health = (URL("http://127.0.0.1:$port/health").openConnection() as HttpURLConnection).apply {
                connectTimeout = 4000
                readTimeout = 4000
            }
            assertEquals(200, health.responseCode)
            assertTrue(health.inputStream.bufferedReader().readText().contains("Nava TV"))
            health.disconnect()
        } finally {
            server.stop()
        }
    }
}
