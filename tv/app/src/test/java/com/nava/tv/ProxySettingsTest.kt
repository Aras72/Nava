package com.nava.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class ProxySettingsTest {

    @Test
    fun parse_httpAndHttpsAndBareHostPort() {
        val bare = ProxySettings.parse("1.2.3.4:8080")
        assertNotNull(bare)
        assertTrue(!bare!!.socks)
        assertEquals("1.2.3.4", bare.host)
        assertEquals(8080, bare.port)
        assertNull(bare.user)

        val http = ProxySettings.parse("http://user:p%40ss@proxy.local:3128")
        assertNotNull(http)
        assertTrue(!http!!.socks)
        assertEquals("proxy.local", http.host)
        assertEquals(3128, http.port)
        assertEquals("user", http.user)
        assertEquals("p@ss", http.pass)

        val https = ProxySettings.parse("https://proxy.local:443/")
        assertNotNull(https)
        assertEquals("proxy.local", https!!.host)
        assertEquals(443, https.port)
    }

    @Test
    fun parse_socksVariants() {
        val s1 = ProxySettings.parse("socks5://u:p@1.2.3.4:1080")
        assertNotNull(s1)
        assertTrue(s1!!.socks)
        assertEquals("1.2.3.4", s1.host)
        assertEquals(1080, s1.port)
        assertEquals("u", s1.user)
        assertEquals("p", s1.pass)

        val s2 = ProxySettings.parse("socks5h://1.2.3.4:1080")
        assertNotNull(s2)
        assertTrue(s2!!.socks)
        assertNull(s2.user)

        val s3 = ProxySettings.parse("socks://1.2.3.4:9050")
        assertNotNull(s3)
        assertTrue(s3!!.socks)
    }

    @Test
    fun parse_telegramLinks() {
        val tgSocks = ProxySettings.parse("tg://socks?server=1.2.3.4&port=1080&user=u&pass=p")
        assertNotNull(tgSocks)
        assertTrue(tgSocks!!.socks)
        assertEquals("1.2.3.4", tgSocks.host)
        assertEquals(1080, tgSocks.port)
        assertEquals("u", tgSocks.user)
        assertEquals("p", tgSocks.pass)

        val tgHttp = ProxySettings.parse("tg://http?server=proxy.example&port=8080")
        assertNotNull(tgHttp)
        assertTrue(!tgHttp!!.socks)
        assertEquals("proxy.example", tgHttp.host)
        assertEquals(8080, tgHttp.port)
    }

    @Test
    fun parse_rejectsInvalidInput() {
        assertNull(ProxySettings.parse(null))
        assertNull(ProxySettings.parse(""))
        assertNull(ProxySettings.parse("   "))
        assertNull(ProxySettings.parse("justhost"))
        assertNull(ProxySettings.parse("ftp://host:21"))
        assertNull(ProxySettings.parse("1.2.3.4:0"))
        assertNull(ProxySettings.parse("1.2.3.4:99999"))
        assertNull(ProxySettings.parse("tg://socks?server=&port=1080"))
        assertNull(ProxySettings.parse("tg://unknown?server=h&port=1"))
    }

    @Test
    fun lanAddress_prefersWifiThenEthernetAndIgnoresUnusable() {
        fun ip(a: Int, b: Int, c: Int, d: Int): InetAddress =
            InetAddress.getByAddress(byteArrayOf(a.toByte(), b.toByte(), c.toByte(), d.toByte()))

        val loopback = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
        val linkLocal = InetAddress.getByAddress(byteArrayOf(169.toByte(), 254.toByte(), 1, 2))
        val wifi6 = InetAddress.getByName("fe80::1")

        assertEquals(
            "192.168.1.23",
            LanAddress.pickIpv4(
                listOf(
                    Pair("lo", listOf(loopback)),
                    Pair("eth0", listOf(ip(10, 0, 0, 7))),
                    Pair("wlan0", listOf(wifi6, linkLocal, ip(192, 168, 1, 23)))
                )
            )
        )
        assertEquals(
            "10.0.0.7",
            LanAddress.pickIpv4(
                listOf(
                    Pair("lo", listOf(loopback)),
                    Pair("eth0", listOf(ip(10, 0, 0, 7))),
                    Pair("wlan0", listOf(linkLocal))
                )
            )
        )
        assertNull(LanAddress.pickIpv4(listOf(Pair("lo", listOf(loopback)))))
        assertNull(LanAddress.pickIpv4(emptyList()))
    }

    @Test
    fun groupForGemini_splitsByLinesAndChars() {
        val texts = (1..45).map { "line $it" }
        val groups = TranslationPipeline.groupForGemini(texts, maxLines = 20, maxChars = 1600)
        assertEquals(listOf(20, 20, 5), groups.map { it.size })
        assertEquals(0, groups[0][0].first)
        assertEquals(20, groups[1][0].first)
        assertEquals(44, groups[2].last().first)

        val long = listOf("a".repeat(900), "b".repeat(900), "c".repeat(100))
        val byChars = TranslationPipeline.groupForGemini(long, maxLines = 20, maxChars = 1600)
        assertEquals(2, byChars.size)
        assertEquals(1, byChars[0].size)
        assertEquals(2, byChars[1].size)
    }
}
