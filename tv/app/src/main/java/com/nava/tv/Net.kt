package com.nava.tv

import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.Authenticator
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.PasswordAuthentication
import java.net.Proxy
import java.net.URL
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.Locale

/**
 * Optional proxy settings (HTTP / HTTPS / SOCKS5) parsed from a single text field, mirroring
 * Nava's desktop "Net / AI" behaviour:
 *   host:port · http://[user:pass@]host:port · https://[user:pass@]host:port
 *   socks5://[user:pass@]host:port · socks5h://… · socks://…
 *   tg://socks?server=…&port=…&user=…&pass=… · tg://http?server=…&port=…
 */
data class ProxySettings(
    val socks: Boolean,
    val host: String,
    val port: Int,
    val user: String? = null,
    val pass: String? = null
) {
    fun toJavaProxy(): Proxy =
        Proxy(if (socks) Proxy.Type.SOCKS else Proxy.Type.HTTP, InetSocketAddress.createUnresolved(host, port))

    companion object {
        fun parse(raw: String?): ProxySettings? {
            val s = raw?.trim().orEmpty()
            if (s.isEmpty()) return null
            if (s.startsWith("tg://", ignoreCase = true)) {
                val q = s.substringAfter('?', "")
                val params = HashMap<String, String>()
                for (pair in q.split('&')) {
                    val i = pair.indexOf('=')
                    if (i <= 0) continue
                    val k = dec(pair.substring(0, i)).lowercase(Locale.US)
                    val v = dec(pair.substring(i + 1))
                    params[k] = v
                }
                val host = params["server"]?.trim().orEmpty()
                val port = params["port"]?.trim()?.toIntOrNull() ?: 0
                if (host.isEmpty() || port !in 1..65535) return null
                val socks = s.startsWith("tg://socks", ignoreCase = true)
                if (!socks && !s.startsWith("tg://http", ignoreCase = true)) return null
                return ProxySettings(
                    socks = socks,
                    host = host,
                    port = port,
                    user = params["user"]?.ifEmpty { null },
                    pass = params["pass"]?.ifEmpty { null }
                )
            }
            var socks = false
            var rest = s
            val schemeIdx = s.indexOf("://")
            if (schemeIdx >= 0) {
                val scheme = s.substring(0, schemeIdx).lowercase(Locale.US)
                when (scheme) {
                    "http", "https" -> socks = false
                    "socks", "socks5", "socks5h" -> socks = true
                    else -> return null
                }
                rest = s.substring(schemeIdx + 3)
            }
            rest = rest.substringBefore('/').substringBefore('?').substringBefore('#')
            var user: String? = null
            var pass: String? = null
            val at = rest.lastIndexOf('@')
            if (at >= 0) {
                val cred = rest.substring(0, at)
                rest = rest.substring(at + 1)
                val colon = cred.indexOf(':')
                if (colon >= 0) {
                    user = dec(cred.substring(0, colon)).ifEmpty { null }
                    pass = dec(cred.substring(colon + 1)).ifEmpty { null }
                } else {
                    user = dec(cred).ifEmpty { null }
                }
            }
            val colon = rest.lastIndexOf(':')
            if (colon <= 0) return null
            val host = rest.substring(0, colon).trim().trim('[', ']')
            val port = rest.substring(colon + 1).trim().toIntOrNull() ?: return null
            if (host.isEmpty() || port !in 1..65535) return null
            return ProxySettings(socks, host, port, user, pass)
        }

        private fun dec(s: String): String = try {
            URLDecoder.decode(s.replace("+", "%2B"), "UTF-8")
        } catch (_: Throwable) {
            s
        }
    }
}

/** Minimal HTTP helper (HttpURLConnection) that routes through the optional proxy. */
object Net {
    @Volatile
    var proxy: ProxySettings? = null
        private set

    private val noAuth = object : Authenticator() {
        override fun getPasswordAuthentication(): PasswordAuthentication? = null
    }

    fun configure(proxyUrl: String?) {
        val p = ProxySettings.parse(proxyUrl)
        proxy = p
        val user = p?.user
        if (p != null && !user.isNullOrEmpty()) {
            val pass = p.pass.orEmpty()
            Authenticator.setDefault(object : Authenticator() {
                override fun getPasswordAuthentication(): PasswordAuthentication? {
                    if (requestorType == RequestorType.PROXY) {
                        return PasswordAuthentication(user, pass.toCharArray())
                    }
                    return null
                }
            })
        } else {
            Authenticator.setDefault(noAuth)
        }
    }

    data class Response(val code: Int, val bytes: ByteArray) {
        val text: String get() = String(bytes, Charsets.UTF_8)
    }

    fun request(
        url: String,
        method: String = "GET",
        headers: Map<String, String> = emptyMap(),
        body: ByteArray? = null,
        connectMs: Int = 4000,
        readMs: Int = 6000,
        maxBody: Int = 4 * 1024 * 1024
    ): Response {
        val p = proxy
        val conn: HttpURLConnection = if (p != null) {
            URL(url).openConnection(p.toJavaProxy()) as HttpURLConnection
        } else {
            URL(url).openConnection() as HttpURLConnection
        }
        try {
            conn.requestMethod = method
            conn.connectTimeout = connectMs
            conn.readTimeout = readMs
            conn.instanceFollowRedirects = true
            conn.useCaches = false
            for ((k, v) in headers) conn.setRequestProperty(k, v)
            if (body != null) {
                conn.doOutput = true
                conn.setFixedLengthStreamingMode(body.size)
                conn.outputStream.use { it.write(body) }
            }
            val code = conn.responseCode
            val stream: InputStream? = if (code in 200..299) conn.inputStream else conn.errorStream
            val bytes = try {
                if (stream != null) readLimited(stream, maxBody) else ByteArray(0)
            } finally {
                try {
                    stream?.close()
                } catch (_: Exception) {
                }
            }
            return Response(code, bytes)
        } finally {
            try {
                conn.disconnect()
            } catch (_: Exception) {
            }
        }
    }

    private fun readLimited(stream: InputStream, max: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            out.write(buf, 0, n)
            if (out.size() >= max) break
        }
        return out.toByteArray()
    }

    /** RFC 3986 percent-encoding with %20 for spaces (same shape as the desktop chain). */
    fun urlEncode(s: String): String = URLEncoder.encode(s, "UTF-8").replace("+", "%20")
}
