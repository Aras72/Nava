package com.nava.tv

import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.util.Locale

/** What the phone page sends to the TV: the pasted link/share text and an optional language. */
data class QrSendRequest(val url: String, val lang: String?)

/**
 * The dark, mobile-friendly page served by the TV over local Wi-Fi plus its request parsing.
 * Everything here is plain text/JSON — unit-tested on the JVM without a device.
 */
object QrWebPage {
    const val DEFAULT_PORT = 8756

    /** Validates a request: returns an error message for the phone page, or null when usable. */
    fun validate(req: QrSendRequest): String? {
        if (req.url.isBlank()) return "Paste a YouTube link first."
        val id = YouTubeCaptions.extractVideoIdFromText(req.url)
        if (id == null) return "That doesn't look like a YouTube link. Paste a youtube.com/watch or youtu.be link."
        return null
    }

    fun normalizeLang(lang: String?): String? {
        val l = lang?.trim()?.lowercase(Locale.US).orEmpty()
        return if (l == "fa" || l == "en" || l == "tr") l else null
    }

    /**
     * Parses POST /send bodies: JSON `{"url":"…","lang":"fa"}` or form-urlencoded
     * `url=…&lang=fa` (also accepts `text` as the URL key). Returns null when no link is present.
     */
    fun parseSendBody(body: String, contentType: String?): QrSendRequest? {
        if (body.isBlank()) return null
        val ct = contentType?.lowercase(Locale.US).orEmpty()
        if (ct.contains("application/json")) {
            return try {
                val j = JSONObject(body)
                val url = j.optString("url", "").ifBlank { j.optString("text", j.optString("link", "")) }.trim()
                if (url.isEmpty()) return null
                QrSendRequest(url, normalizeLang(j.optString("lang", "")))
            } catch (_: Throwable) {
                null
            }
        }
        return parseForm(body)
    }

    private fun parseForm(body: String): QrSendRequest? {
        var url = ""
        var lang: String? = null
        for (pair in body.split('&')) {
            val i = pair.indexOf('=')
            if (i <= 0) continue
            val k = decode(pair.substring(0, i)).lowercase(Locale.US)
            val v = decode(pair.substring(i + 1)).trim()
            when (k) {
                "url", "text", "link" -> if (url.isEmpty()) url = v
                "lang" -> lang = normalizeLang(v)
            }
        }
        if (url.isEmpty()) return null
        return QrSendRequest(url, lang)
    }

    private fun decode(s: String): String = try {
        URLDecoder.decode(s, "UTF-8")
    } catch (_: Throwable) {
        s
    }

    private fun esc(s: String): String = s
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace("\"", "&quot;")
        .replace("'", "&#39;")

    /** The self-contained page opened on the phone after scanning the QR code. */
    fun buildMobileHtml(tvName: String, defaultLang: String): String {
        val lang = normalizeLang(defaultLang) ?: "fa"
        val selFa = if (lang == "fa") " class=\"on\"" else ""
        val selEn = if (lang == "en") " class=\"on\"" else ""
        val selTr = if (lang == "tr") " class=\"on\"" else ""
        return """<!DOCTYPE html>
<html lang="fa" dir="rtl">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="theme-color" content="#0B0C0E">
<meta name="robots" content="noindex">
<title>Nava TV — ارسال به تلویزیون</title>
<style>
:root{--bg:#0B0C0E;--card:#15181D;--card2:#1B1E24;--stroke:#262B33;--bone:#F2ECE1;--muted:#8A909C;--mint:#9FE3C2;--mint-soft:#CFF5E3;--silver:#C9D1DC;}
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent;}
html,body{margin:0;min-height:100%;background:#0B0C0E;background-image:radial-gradient(120% 70% at 50% 0%,#1A1F27 0%,#0B0C0E 62%);color:var(--bone);font-family:system-ui,-apple-system,'Segoe UI',Roboto,'Noto Sans Arabic','Tahoma',sans-serif;}
.wrap{max-width:520px;margin:0 auto;padding:24px 18px 36px;}
.brand{display:flex;align-items:center;gap:11px;justify-content:center;margin:6px 0 18px;}
.mark{width:36px;height:36px;border-radius:11px;background:linear-gradient(145deg,#2C323C,#0E1013);border:1px solid #343B47;display:flex;align-items:center;justify-content:center;box-shadow:0 6px 18px rgba(0,0,0,.5);}
.brand b{font-size:19px;letter-spacing:2px;font-weight:800;color:var(--bone);}
.brand em{display:block;font-style:normal;font-size:11px;color:var(--muted);letter-spacing:.3px;margin-top:1px;}
.brand>div{text-align:left;direction:ltr;}
.card{background:linear-gradient(180deg,rgba(27,30,36,.94),rgba(17,19,23,.96));border:1px solid var(--stroke);border-radius:22px;padding:19px 18px 18px;box-shadow:0 22px 60px rgba(0,0,0,.5);}
h1{font-size:17px;margin:0 0 6px;font-weight:700;line-height:1.6;}
.sub{font-size:12.5px;color:var(--muted);line-height:1.9;margin:0 0 15px;}
textarea{width:100%;min-height:98px;resize:vertical;background:#0D0F12;border:1px solid var(--stroke);border-radius:15px;color:var(--bone);padding:13px 14px;font:15px/1.7 inherit;direction:ltr;text-align:left;outline:none;display:block;}
textarea:focus{border-color:rgba(159,227,194,.6);box-shadow:0 0 0 3px rgba(159,227,194,.12);}
textarea::placeholder{color:#5D6470;}
.lbl{font-size:11.5px;letter-spacing:.5px;color:var(--muted);margin:15px 0 8px;font-weight:600;}
.seg{display:flex;gap:8px;}
.seg button{flex:1;appearance:none;-webkit-appearance:none;border:1px solid var(--stroke);background:#101217;color:var(--bone);border-radius:13px;padding:11px 4px;font:600 13.5px inherit;cursor:pointer;}
.seg button.on{background:rgba(159,227,194,.13);border-color:rgba(159,227,194,.7);color:var(--mint);}
.send{width:100%;margin-top:17px;border:0;border-radius:15px;padding:16px;font:800 15.5px inherit;color:#08120E;background:linear-gradient(180deg,#B9F0D5,#86D6B1);cursor:pointer;letter-spacing:.2px;box-shadow:0 10px 26px rgba(134,214,177,.16);}
.send:active{transform:translateY(1px);}
.send[disabled]{opacity:.55;}
.msg{margin-top:12px;border-radius:13px;padding:11px 13px;font-size:13px;line-height:1.8;display:none;}
.msg.ok{display:block;background:rgba(159,227,194,.10);border:1px solid rgba(159,227,194,.45);color:var(--mint-soft);}
.msg.err{display:block;background:rgba(226,199,153,.10);border:1px solid rgba(226,199,153,.5);color:#F0D8B5;}
.tip{margin-top:13px;font-size:11.5px;color:#6F7682;line-height:1.8;text-align:center;}
.foot{margin-top:18px;text-align:center;font-size:11px;color:#5B626D;line-height:1.8;}
</style>
</head>
<body>
<div class="wrap">
  <div class="brand">
    <div class="mark">
      <svg width="22" height="22" viewBox="0 0 24 24" fill="none"><path d="M2 13c1.6 0 1.6-2.4 3.2-2.4S6.8 15 8.4 15s1.6-6 3.2-6 1.6 9 3.2 9 1.6-7 3.2-7 1.6 2.6 3.2 2.6c.5 0 .8-.2.8-.4" stroke="#C9D1DC" stroke-width="1.6" stroke-linecap="round"/></svg>
    </div>
    <div><b>NAVA TV</b><em>__TV_NAME__</em></div>
  </div>
  <div class="card">
    <h1>لینک یوتیوب را به تلویزیون بفرست</h1>
    <p class="sub">این صفحه از خودِ تلویزیون روی وای‌فای خانه باز شده است. لینک ویدیو را بچسبان تا تلویزیون زیرنویس‌هایش را بگیرد، ترجمه کند و همان‌جا پخشش کند.</p>
    <textarea id="url" placeholder="https://www.youtube.com/watch?v=…  یا  https://youtu.be/…" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck="false"></textarea>
    <div class="lbl">زبان زیرنویس · SUBTITLE LANGUAGE</div>
    <div class="seg">
      <button type="button" data-lang="fa"__SEL_FA__>فارسی</button>
      <button type="button" data-lang="en"__SEL_EN__>English</button>
      <button type="button" data-lang="tr"__SEL_TR__>Türkçe</button>
    </div>
    <button class="send" id="send" type="button">ارسال به تلویزیون</button>
    <div class="msg" id="msg"></div>
    <div class="tip">می‌توانی کل متن اشتراک‌گذاشته‌شده از اپ یوتیوب را هم همین‌جا بچسبانی؛ لینک داخلش پیدا می‌شود.</div>
  </div>
  <div class="foot">Nava TV · local Wi‑Fi sender · nothing leaves your home network</div>
</div>
<script>
(function(){
  var lang='__LANG__';
  var buttons=document.querySelectorAll('.seg button');
  var msg=document.getElementById('msg');
  var sendBtn=document.getElementById('send');
  var input=document.getElementById('url');
  function show(kind,text){ msg.className='msg '+kind; msg.textContent=text; }
  function pick(l){
    lang=l;
    for(var i=0;i<buttons.length;i++){ buttons[i].className = buttons[i].getAttribute('data-lang')===l ? 'on' : ''; }
  }
  for(var i=0;i<buttons.length;i++){
    buttons[i].addEventListener('click', function(ev){ pick(ev.currentTarget.getAttribute('data-lang')); });
  }
  sendBtn.addEventListener('click', function(){
    var url=input.value.trim();
    if(!url){ show('err','لینک یوتیوب را وارد کن.'); return; }
    sendBtn.disabled=true;
    show('ok','در حال فرستادن به تلویزیون…');
    fetch('/send',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({url:url,lang:lang})})
      .then(function(r){ return r.json().then(function(d){ return {ok:r.ok,data:d}; }); })
      .then(function(res){
        sendBtn.disabled=false;
        var d=res.data||{};
        if(res.ok && d.ok){ show('ok','فرستاده شد! تلویزیون دارد زیرنویس‌ها را آماده می‌کند…'); input.value=''; }
        else { show('err', d.error || 'فرستادن نشد.'); }
      })
      .catch(function(){
        sendBtn.disabled=false;
        show('err','اتصال به تلویزیون برقرار نشد. مطمئن شو گوشی به همان وای‌فای تلویزیون وصل است.');
      });
  });
})();
</script>
</body>
</html>
"""
            .replace("__TV_NAME__", esc(tvName.ifBlank { "Android TV" }))
            .replace("__SEL_FA__", selFa)
            .replace("__SEL_EN__", selEn)
            .replace("__SEL_TR__", selTr)
            .replace("__LANG__", lang)
    }
}

/**
 * Tiny embedded HTTP server bound to 0.0.0.0 on the TV's LAN interface. It is started only while
 * the main screen is in the foreground and stopped in onStop()/onDestroy(). Serves the phone page
 * (GET /) and accepts a link (POST /send).
 */
class QrSendServer(
    private val preferredPort: Int = QrWebPage.DEFAULT_PORT,
    private val htmlProvider: () -> String,
    private val onSend: (QrSendRequest) -> String
) {
    @Volatile
    private var serverSocket: ServerSocket? = null

    @Volatile
    var port: Int = 0
        private set

    @Volatile
    private var running = false

    fun start(): Int {
        val ss = try {
            bind(preferredPort)
        } catch (_: Exception) {
            bind(0)
        }
        serverSocket = ss
        port = ss.localPort
        running = true
        Thread({
            while (running && !ss.isClosed) {
                val sock = try {
                    ss.accept()
                } catch (_: Exception) {
                    if (ss.isClosed || !running) break else continue
                }
                Thread({ handle(sock) }, "nava-tv-qr-client").apply { isDaemon = true; start() }
            }
        }, "nava-tv-qr-server").apply {
            isDaemon = true
            start()
        }
        return port
    }

    private fun bind(p: Int): ServerSocket {
        val ss = ServerSocket()
        ss.reuseAddress = true
        ss.bind(InetSocketAddress(InetAddress.getByName("0.0.0.0"), p), 16)
        return ss
    }

    fun stop() {
        running = false
        try {
            serverSocket?.close()
        } catch (_: Exception) {
        }
        serverSocket = null
    }

    private fun handle(sock: Socket) {
        try {
            sock.use { s ->
                s.soTimeout = 5000
                val input = BufferedInputStream(s.getInputStream())
                val headerText = readHeaders(input) ?: return
                val lines = headerText.split("\r\n")
                val requestLine = lines.firstOrNull() ?: return
                val parts = requestLine.split(" ")
                val method = parts.getOrNull(0).orEmpty().uppercase(Locale.US)
                val rawPath = parts.getOrNull(1).orEmpty().ifEmpty { "/" }
                val path = rawPath.substringBefore('?')
                val headers = HashMap<String, String>()
                for (i in 1 until lines.size) {
                    val l = lines[i]
                    val c = l.indexOf(':')
                    if (c > 0) headers[l.substring(0, c).trim().lowercase(Locale.US)] = l.substring(c + 1).trim()
                }
                var body = ""
                if (method == "POST") {
                    val len = headers["content-length"]?.toIntOrNull() ?: 0
                    if (len > 0 && len <= 64 * 1024) {
                        val buf = ByteArray(len)
                        var off = 0
                        while (off < len) {
                            val n = input.read(buf, off, len - off)
                            if (n < 0) break
                            off += n
                        }
                        body = String(buf, 0, off, Charsets.UTF_8)
                    }
                }
                respond(s, method, path, headers, body)
            }
        } catch (_: Exception) {
        }
    }

    private fun respond(s: Socket, method: String, path: String, headers: Map<String, String>, body: String) {
        val out = s.getOutputStream()
        when {
            method == "GET" && (path == "/" || path == "/index.html") -> {
                write(out, 200, "text/html; charset=utf-8", htmlProvider().toByteArray(Charsets.UTF_8))
            }
            method == "GET" && path == "/health" -> {
                write(out, 200, "application/json; charset=utf-8", "{\"ok\":true,\"app\":\"Nava TV\"}".toByteArray(Charsets.UTF_8))
            }
            method == "GET" && (path == "/favicon.ico" || path == "/apple-touch-icon.png") -> {
                write(out, 204, "image/x-icon", ByteArray(0))
            }
            method == "POST" && path == "/send" -> {
                val req = QrWebPage.parseSendBody(body, headers["content-type"])
                if (req == null) {
                    writeJson(out, 400, "{\"ok\":false,\"error\":\"Paste a YouTube link first.\"}")
                    return
                }
                val err = QrWebPage.validate(req)
                if (err != null) {
                    writeJson(out, 400, JSONObject().put("ok", false).put("error", err).toString())
                    return
                }
                val result = try {
                    onSend(req)
                } catch (t: Throwable) {
                    "{\"ok\":false,\"error\":\"TV could not start this video.\"}"
                }
                writeJson(out, 200, result)
            }
            method == "OPTIONS" -> {
                write(out, 204, "text/plain; charset=utf-8", ByteArray(0))
            }
            else -> {
                writeJson(out, 404, "{\"ok\":false,\"error\":\"not found\"}")
            }
        }
    }

    private fun writeJson(out: java.io.OutputStream, code: Int, json: String) {
        write(out, code, "application/json; charset=utf-8", json.toByteArray(Charsets.UTF_8))
    }

    private fun write(out: java.io.OutputStream, code: Int, ctype: String, body: ByteArray) {
        val reason = when (code) {
            200 -> "OK"
            204 -> "No Content"
            400 -> "Bad Request"
            404 -> "Not Found"
            else -> "Error"
        }
        val head = "HTTP/1.1 $code $reason\r\nContent-Type: $ctype\r\nContent-Length: ${body.size}\r\n" +
            "Cache-Control: no-store\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n"
        out.write(head.toByteArray(Charsets.US_ASCII))
        if (body.isNotEmpty()) out.write(body)
        out.flush()
    }

    /** Reads request headers up to the blank line (CRLFCRLF), capped at 32 KB. */
    private fun readHeaders(input: InputStream): String? {
        val buf = ByteArrayOutputStream()
        var matched = 0
        val target = byteArrayOf(13, 10, 13, 10)
        while (buf.size() < 32 * 1024) {
            val b = input.read()
            if (b < 0) return null
            buf.write(b)
            if (b.toByte() == target[matched]) {
                matched++
                if (matched == 4) {
                    val bytes = buf.toByteArray()
                    return String(bytes, 0, bytes.size - 4, Charsets.ISO_8859_1)
                }
            } else {
                matched = if (b.toByte() == target[0]) 1 else 0
            }
        }
        return null
    }
}
