package com.nava.tv

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import java.util.Locale

/**
 * Full-screen YouTube player for Android TV with a native, sofa-readable Vazirmatn subtitle pill.
 *
 * The video is a YouTube IFrame player (controls hidden) loaded from a tiny localhost HTTP server
 * (so the IFrame API has a real origin — no Error 153). The page polls the player every 100 ms and
 * pushes the active cue + playback state to [TvBridge]; everything visible (subtitles, progress,
 * hints) is native so it stays crisp on a TV at viewing distance.
 *
 * D-pad controls:
 *   OK / Enter      play · pause
 *   ◀ / ▶           seek −10 s / +10 s
 *   ▲               toggle original line under the translation
 *   ▼ / Menu        cycle subtitle size (Small · Medium · Large · XL)
 *   Back            exit to the main screen
 */
class YouTubePlayerActivity : Activity() {

    private val main = Handler(Looper.getMainLooper())

    private lateinit var root: FrameLayout
    private lateinit var webView: WebView
    private lateinit var pill: LinearLayout
    private lateinit var txtTrans: TextView
    private lateinit var txtOrig: TextView
    private lateinit var loadingText: TextView
    private lateinit var topHud: LinearLayout
    private lateinit var txtTitle: TextView
    private lateinit var txtHelp: TextView
    private lateinit var bottomHud: LinearLayout
    private lateinit var txtState: TextView
    private lateinit var txtPos: TextView
    private lateinit var txtDur: TextView
    private lateinit var progress: ProgressBar
    private lateinit var txtFlash: TextView
    private lateinit var noticeCard: LinearLayout
    private lateinit var txtNoticeTitle: TextView
    private lateinit var txtNoticeText: TextView

    private var server: YouTubePageServer? = null
    private var videoId: String = ""

    private val fontSizes = floatArrayOf(24f, 30f, 36f, 42f)
    private val fontNames = arrayOf("Small", "Medium", "Large", "XL")
    private var fontIndex = 1
    private val fontSp: Float get() = fontSizes[fontIndex]

    private var showOriginal = false
    private var lastTrans = ""
    private var lastOrig = ""
    private var lastRtl = true

    private var playerState = -1
    private var lastReportedState = -99
    private var durationMs = 0L
    private var positionMs = 0L
    private var ready = false

    private val vazirMedium: Typeface by lazy { Ui.typeface(this, 1) }
    private val sansMedium: Typeface by lazy { Ui.sansMedium() }

    private val hideHud = Runnable {
        if (playerState == 1) {
            topHud.visibility = View.GONE
            bottomHud.visibility = View.GONE
        }
    }

    private val hideFlash = Runnable { txtFlash.visibility = View.GONE }

    private fun dp(v: Float): Int = Ui.dp(this, v)

    // -----------------------------------------------------------------------
    // Lifecycle
    // -----------------------------------------------------------------------

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.statusBarColor = Color.BLACK
        window.navigationBarColor = Color.BLACK

        videoId = intent.getStringExtra("videoId") ?: ""
        val res = YouTubeStore.loadCurrent(this)?.takeIf { it.videoId == videoId }
        if (res == null) {
            finish()
            return
        }

        buildUi(res.title, res.targetLang)

        val html = YouTubeCaptions.buildPlayerHtml(
            res.videoId,
            res.title,
            res.cues,
            res.targetLang,
            res.sourceLang,
            nativeBridge = true
        )
        val fontBytes = try {
            assets.open("fonts/Vazirmatn-Medium.ttf").use { it.readBytes() }
        } catch (_: Throwable) {
            ByteArray(0)
        }
        val srv = YouTubePageServer(html, fontBytes)
        server = srv
        val port = try {
            srv.start()
        } catch (_: Throwable) {
            finish()
            return
        }
        val url = "http://127.0.0.1:$port/"
        webView.loadUrl(url, mapOf("Referer" to url))
        hideSystemBars()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
    }

    override fun onPause() {
        try {
            if (ready) {
                webView.evaluateJavascript("window.__navaPause&&window.__navaPause()", null)
            }
            webView.onPause()
        } catch (_: Throwable) {
        }
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        try {
            webView.onResume()
        } catch (_: Throwable) {
        }
    }

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        try {
            server?.stop()
        } catch (_: Throwable) {
        }
        try {
            webView.removeJavascriptInterface("NavaBridge")
            webView.loadUrl("about:blank")
            webView.destroy()
        } catch (_: Throwable) {
        }
        super.onDestroy()
    }

    private fun hideSystemBars() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.let {
                it.hide(WindowInsets.Type.systemBars())
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                    View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                    View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                )
        }
    }

    // -----------------------------------------------------------------------
    // UI
    // -----------------------------------------------------------------------

    private fun pillBg(fill: Int, stroke: Int, radiusDp: Float): GradientDrawable =
        Ui.rounded(fill, stroke, radiusDp, this)

    private fun buildUi(title: String, targetLang: String) {
        root = FrameLayout(this)
        root.setBackgroundColor(Color.BLACK)
        root.layoutDirection = View.LAYOUT_DIRECTION_LTR

        webView = WebView(this)
        webView.setBackgroundColor(Color.BLACK)
        val s: WebSettings = webView.settings
        s.javaScriptEnabled = true
        s.domStorageEnabled = true
        s.mediaPlaybackRequiresUserGesture = false
        s.useWideViewPort = true
        s.loadWithOverviewMode = true
        s.databaseEnabled = true
        s.cacheMode = WebSettings.LOAD_DEFAULT
        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean = false
        }
        webView.webChromeClient = object : WebChromeClient() {}
        webView.isFocusable = false
        webView.isFocusableInTouchMode = false
        webView.addJavascriptInterface(TvBridge(), "NavaBridge")
        root.addView(
            webView,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        // Native synced subtitle pill (Vazirmatn, RTL for Persian) — sofa-readable.
        pill = LinearLayout(this)
        pill.orientation = LinearLayout.VERTICAL
        pill.gravity = Gravity.CENTER
        setPaddingDp(pill, 20f, 12f, 20f, 12f)
        pill.background = pillBg(0xCC0B0C0E.toInt(), 0x33F2ECE1, 18f)
        pill.elevation = dp(8f).toFloat()
        pill.visibility = View.GONE

        txtTrans = TextView(this)
        txtTrans.setTextColor(Ui.BONE)
        txtTrans.setTextSize(TypedValue.COMPLEX_UNIT_SP, 30f)
        txtTrans.setLineSpacing(0f, 1.16f)
        txtTrans.includeFontPadding = false
        txtTrans.gravity = Gravity.CENTER
        txtTrans.maxLines = 3
        txtTrans.ellipsize = TextUtils.TruncateAt.END
        pill.addView(txtTrans)

        txtOrig = TextView(this)
        txtOrig.setTextColor(0xFFB8C0CE.toInt())
        txtOrig.setLineSpacing(0f, 1.1f)
        txtOrig.includeFontPadding = false
        txtOrig.gravity = Gravity.CENTER
        txtOrig.maxLines = 2
        txtOrig.ellipsize = TextUtils.TruncateAt.END
        txtOrig.visibility = View.GONE
        val olp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        )
        olp.topMargin = dp(6f)
        pill.addView(txtOrig, olp)

        val pillLp = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        pillLp.gravity = Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
        pillLp.bottomMargin = dp(70f)
        root.addView(pill, pillLp)

        // Loading text
        loadingText = Ui.tv(this, "Loading video…", 18f, Ui.MUTED, 1)
        loadingText.gravity = Gravity.CENTER
        val llp = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        llp.gravity = Gravity.CENTER
        root.addView(loadingText, llp)

        // Top HUD: title + control hints
        topHud = LinearLayout(this)
        topHud.orientation = LinearLayout.VERTICAL
        setPaddingDp(topHud, 28f, 18f, 28f, 12f)
        topHud.gravity = Gravity.CENTER_HORIZONTAL
        topHud.visibility = View.GONE

        txtTitle = Ui.tv(this, title.trim().ifEmpty { "Nava TV" }, 15f, Ui.SILVER, 1)
        txtTitle.maxLines = 1
        txtTitle.ellipsize = TextUtils.TruncateAt.END
        topHud.addView(txtTitle, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT))

        txtHelp = Ui.tv(
            this,
            "OK Play / Pause   ·   ◀ ▶  −/+10s   ·   ▲ Original line   ·   ▼ Menu  Size   ·   BACK Exit",
            13.5f, Ui.MUTED, 0
        )
        val hlp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        )
        hlp.topMargin = dp(6f)
        topHud.addView(txtHelp, hlp)

        val topLp = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        topLp.gravity = Gravity.TOP
        topLp.topMargin = dp(14f)
        root.addView(topHud, topLp)

        // Bottom HUD: state icon + time + thin progress bar
        bottomHud = LinearLayout(this)
        bottomHud.orientation = LinearLayout.VERTICAL
        setPaddingDp(bottomHud, 28f, 10f, 28f, 16f)
        bottomHud.background = Ui.verticalGradient(0x00000000, 0xCC000000.toInt(), 0f, this)
        bottomHud.visibility = View.GONE

        val row = LinearLayout(this)
        row.orientation = LinearLayout.HORIZONTAL
        row.gravity = Gravity.CENTER_VERTICAL
        row.layoutDirection = View.LAYOUT_DIRECTION_LTR

        txtState = Ui.tv(this, "▶", 16f, Ui.MINT, 1)
        row.addView(txtState)

        txtPos = Ui.tv(this, "0:00", 15f, Ui.BONE, 1)
        val posLp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        )
        posLp.leftMargin = dp(10f)
        row.addView(txtPos, posLp)

        row.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))

        txtDur = Ui.tv(this, "0:00", 15f, Ui.MUTED, 0)
        row.addView(txtDur)

        bottomHud.addView(row, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT))

        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal)
        progress.max = 1000
        progress.progress = 0
        progress.progressTintList = android.content.res.ColorStateList.valueOf(Ui.MINT)
        progress.progressBackgroundTintList = android.content.res.ColorStateList.valueOf(0x33FFFFFF)
        val plp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            dp(4f)
        )
        plp.topMargin = dp(8f)
        bottomHud.addView(progress, plp)

        val botLp = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        botLp.gravity = Gravity.BOTTOM
        root.addView(bottomHud, botLp)

        // Transient action flash ("Original line: ON", "▶ Play", …)
        txtFlash = Ui.tv(this, "", 17f, Ui.BONE, 1)
        txtFlash.setPadding(dp(18f), dp(8f), dp(18f), dp(8f))
        txtFlash.background = pillBg(0xE614161A.toInt(), 0x559FE3C2, 20f)
        txtFlash.gravity = Gravity.CENTER
        txtFlash.visibility = View.GONE
        val flp = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        flp.gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
        flp.topMargin = dp(110f)
        root.addView(txtFlash, flp)

        // Error / notice card
        noticeCard = LinearLayout(this)
        noticeCard.orientation = LinearLayout.VERTICAL
        noticeCard.gravity = Gravity.CENTER
        noticeCard.setGravity(Gravity.CENTER)
        setPaddingDp(noticeCard, 30f, 24f, 30f, 24f)
        noticeCard.background = pillBg(0xF2101216.toInt(), 0x88E2C799.toInt(), 18f)
        noticeCard.visibility = View.GONE

        txtNoticeTitle = Ui.tv(this, "Playback error", 20f, Ui.AMBER, 2)
        txtNoticeTitle.gravity = Gravity.CENTER
        noticeCard.addView(txtNoticeTitle)

        txtNoticeText = Ui.tv(this, "", 16.5f, Ui.BONE, 0)
        txtNoticeText.gravity = Gravity.CENTER
        txtNoticeText.setLineSpacing(0f, 1.3f)
        val nlp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        )
        nlp.topMargin = dp(10f)
        noticeCard.addView(txtNoticeText, nlp)

        val txtNoticeHint = Ui.tv(this, "Press BACK to go back", 13.5f, Ui.MUTED, 0)
        txtNoticeHint.gravity = Gravity.CENTER
        val nhl = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        )
        nhl.topMargin = dp(14f)
        noticeCard.addView(txtNoticeHint, nhl)

        val nclp = FrameLayout.LayoutParams(
            dp(520f),
            FrameLayout.LayoutParams.WRAP_CONTENT
        )
        nclp.gravity = Gravity.CENTER
        root.addView(noticeCard, nclp)

        setContentView(root)
        root.isFocusable = true
        root.requestFocus()
        updatePillWidth()
        applySubtitleStyle()
    }

    private fun setPaddingDp(v: View, l: Float, t: Float, r: Float, b: Float) {
        v.setPadding(dp(l), dp(t), dp(r), dp(b))
    }

    private fun updatePillWidth() {
        val dm = resources.displayMetrics
        val w = minOf((dm.widthPixels * 0.84f).toInt(), dp(1000f)).coerceAtLeast(dp(240f))
        val lp = pill.layoutParams as? FrameLayout.LayoutParams ?: return
        lp.width = w
        lp.gravity = Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
        lp.bottomMargin = dp(70f)
        pill.layoutParams = lp
    }

    private fun applySubtitleStyle() {
        txtTrans.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSp)
        txtOrig.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSp * 0.64f)
    }

    // -----------------------------------------------------------------------
    // Subtitles
    // -----------------------------------------------------------------------

    private fun showCue(t: String, o: String, rtl: Boolean, visible: Boolean) {
        lastTrans = t
        lastOrig = o
        lastRtl = rtl
        if (!visible || t.isBlank()) {
            pill.visibility = View.GONE
            return
        }
        pill.visibility = View.VISIBLE
        txtTrans.text = t
        txtTrans.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSp)
        txtTrans.typeface = if (rtl) vazirMedium else sansMedium
        txtTrans.textDirection = if (rtl) View.TEXT_DIRECTION_RTL else View.TEXT_DIRECTION_LTR
        txtTrans.gravity = Gravity.CENTER
        val showOg = showOriginal && o.isNotBlank() && o != t
        txtOrig.visibility = if (showOg) View.VISIBLE else View.GONE
        if (showOg) {
            txtOrig.text = o
            txtOrig.setTextSize(TypedValue.COMPLEX_UNIT_SP, fontSp * 0.64f)
            txtOrig.typeface = if (Ui.isRtlText(o)) vazirMedium else Typeface.DEFAULT
            txtOrig.textDirection = if (Ui.isRtlText(o)) View.TEXT_DIRECTION_RTL else View.TEXT_DIRECTION_LTR
            txtOrig.gravity = Gravity.CENTER
        }
    }

    // -----------------------------------------------------------------------
    // HUD / state
    // -----------------------------------------------------------------------

    private fun fmtTime(ms: Long): String {
        val total = (ms.coerceAtLeast(0) / 1000).toInt()
        val h = total / 3600
        val m = (total % 3600) / 60
        val s = total % 60
        return if (h > 0) String.format(Locale.US, "%d:%02d:%02d", h, m, s)
        else String.format(Locale.US, "%d:%02d", m, s)
    }

    private fun updateState(state: Int, posMs: Long, durMs: Long) {
        playerState = state
        positionMs = posMs
        durationMs = durMs
        txtPos.text = fmtTime(posMs)
        txtDur.text = fmtTime(durMs)
        progress.progress = if (durMs > 0) ((posMs.toFloat() / durMs) * 1000f).toInt().coerceIn(0, 1000) else 0
        txtState.text = when (state) {
            1 -> "▶"
            2 -> "❚❚"
            3 -> "…"
            0 -> "■"
            5 -> "▶"
            else -> "▶"
        }
        // Only react to real state changes here — the bridge reports position every 500 ms
        // while playing, and those periodic reports must not keep the HUD on screen forever.
        if (state != lastReportedState) {
            lastReportedState = state
            if (state == 1) showHud(false) else showHud(true)
        }
    }

    private fun showHud(keepVisible: Boolean) {
        topHud.visibility = View.VISIBLE
        bottomHud.visibility = View.VISIBLE
        main.removeCallbacks(hideHud)
        if (!keepVisible) main.postDelayed(hideHud, 4000)
    }

    private fun flash(text: String) {
        txtFlash.text = text
        txtFlash.visibility = View.VISIBLE
        main.removeCallbacks(hideFlash)
        main.postDelayed(hideFlash, 1400)
    }

    private fun showNotice(text: String) {
        txtNoticeTitle.text = "Playback error"
        txtNoticeText.text = text
        noticeCard.visibility = View.VISIBLE
        pill.visibility = View.GONE
    }

    // -----------------------------------------------------------------------
    // D-pad keys
    // -----------------------------------------------------------------------

    private fun js(code: String) {
        try {
            webView.evaluateJavascript(code, null)
        } catch (_: Throwable) {
        }
    }

    private fun togglePlay() {
        js("window.__navaPlayPause&&window.__navaPlayPause()")
        if (playerState == 1) flash("❚❚  Pause") else flash("▶  Play")
        showHud(false)
    }

    private fun seek(deltaSec: Int) {
        js("window.__navaSeek&&window.__navaSeek($deltaSec)")
        flash(if (deltaSec < 0) "◀◀  −${-deltaSec}s" else "▶▶  +${deltaSec}s")
        showHud(false)
    }

    private fun toggleOriginal() {
        showOriginal = !showOriginal
        flash("Original line: ${if (showOriginal) "ON" else "OFF"}")
        if (pill.visibility == View.VISIBLE) showCue(lastTrans, lastOrig, lastRtl, true)
        showHud(false)
    }

    private fun cycleFont() {
        fontIndex = (fontIndex + 1) % fontSizes.size
        applySubtitleStyle()
        flash("Subtitle size: ${fontNames[fontIndex]}")
        if (pill.visibility == View.VISIBLE) showCue(lastTrans, lastOrig, lastRtl, true)
        showHud(false)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val code = event.keyCode
        if (event.action == KeyEvent.ACTION_DOWN) {
            when (code) {
                KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER,
                KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
                    if (event.repeatCount == 0) togglePlay()
                    return true
                }
                KeyEvent.KEYCODE_MEDIA_PLAY -> {
                    js("window.__navaPlay&&window.__navaPlay()")
                    flash("▶  Play"); showHud(false); return true
                }
                KeyEvent.KEYCODE_MEDIA_PAUSE -> {
                    js("window.__navaPause&&window.__navaPause()")
                    flash("❚❚  Pause"); showHud(false); return true
                }
                KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_MEDIA_REWIND -> {
                    if (event.repeatCount == 0) seek(-10)
                    return true
                }
                KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> {
                    if (event.repeatCount == 0) seek(10)
                    return true
                }
                KeyEvent.KEYCODE_DPAD_UP -> {
                    if (event.repeatCount == 0) toggleOriginal()
                    return true
                }
                KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MENU -> {
                    if (event.repeatCount == 0) cycleFont()
                    return true
                }
                KeyEvent.KEYCODE_BACK -> {
                    finish()
                    return true
                }
                KeyEvent.KEYCODE_INFO -> {
                    if (event.repeatCount == 0) {
                        flash("OK Play/Pause · ◀▶ Seek · ▲ Original · ▼ Size · BACK Exit")
                        showHud(false)
                    }
                    return true
                }
            }
        } else if (event.action == KeyEvent.ACTION_UP) {
            when (code) {
                KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER,
                KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
                KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
                KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MENU,
                KeyEvent.KEYCODE_BACK -> return true
            }
        }
        return super.dispatchKeyEvent(event)
    }

    // -----------------------------------------------------------------------
    // JS bridge (called on the WebView JS thread)
    // -----------------------------------------------------------------------

    inner class TvBridge {
        @JavascriptInterface
        fun onCue(translated: String?, original: String?, rtl: Boolean, visible: Boolean) {
            val t = translated ?: ""
            val o = original ?: ""
            main.post {
                if (!isDestroyed) showCue(t, o, rtl, visible)
            }
        }

        @JavascriptInterface
        fun onState(state: Int, posMs: Long, durMs: Long) {
            main.post {
                if (!isDestroyed) updateState(state, posMs, durMs)
            }
        }

        @JavascriptInterface
        fun onReady() {
            main.post {
                if (isDestroyed) return@post
                ready = true
                loadingText.visibility = View.GONE
                showHud(true)
                main.removeCallbacks(hideHud)
                main.postDelayed(hideHud, 4000)
            }
        }

        @JavascriptInterface
        fun onEnded() {
            main.post {
                if (!isDestroyed) flash("Video ended — press OK to play again")
            }
        }

        @JavascriptInterface
        fun onError(message: String?) {
            val m = message ?: "Playback error"
            main.post {
                if (!isDestroyed) {
                    loadingText.visibility = View.GONE
                    showNotice(m)
                }
            }
        }
    }
}
