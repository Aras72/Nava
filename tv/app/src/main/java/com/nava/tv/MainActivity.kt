package com.nava.tv

import android.app.Activity
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.AbsListView
import android.widget.BaseAdapter
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.GridView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Nava TV main screen — dark matte charcoal + silver/mint glass.
 *
 *  · Left card: QR code + local URL so a phone on the same Wi-Fi can send a YouTube link
 *    (served by an embedded HTTP server that only runs while this screen is in the foreground).
 *  · Right side: Search YouTube / Paste link / Continue last video, then a D-pad grid of results.
 *  · Preparing a video: captions are fetched, translated (Gemini if a key is set, else the free
 *    chain Google → Google dict → MyMemory → Lingva) and the player opens automatically.
 */
class MainActivity : Activity() {

    private val main = Handler(Looper.getMainLooper())

    private lateinit var root: FrameLayout
    private lateinit var contentWrap: FrameLayout

    private lateinit var segFa: TextView
    private lateinit var segEn: TextView
    private lateinit var segTr: TextView
    private lateinit var btnSettings: TextView

    private lateinit var imgQr: ImageView
    private lateinit var txtQrUrl: TextView
    private lateinit var txtQrHint: TextView

    private lateinit var btnSearch: TextView
    private lateinit var btnPaste: TextView
    private lateinit var btnContinue: TextView
    private lateinit var txtContinueInfo: TextView
    private lateinit var txtResultsEmpty: TextView
    private lateinit var grid: GridView
    private lateinit var txtStatus: TextView

    private val adapter = VideoAdapter()
    private var results: List<VideoItem> = emptyList()
    private var searchToken: Any? = null
    private var lastQuery = ""
    private var lastResult: YouTubeStore.Result? = null

    // overlays (dialogs) currently on screen, top = last
    private val overlays = ArrayList<View>()

    private lateinit var progressOverlay: FrameLayout
    private lateinit var progressTitle: TextView
    private lateinit var progressStatus: TextView
    private lateinit var progressBar: ProgressBar
    private lateinit var btnCancelProgress: TextView

    private var qrServer: QrSendServer? = null
    private var qrPort = 0

    @Volatile
    private var activeCancel: AtomicBoolean? = null
    private var busy = false

    private val overlayDim: Drawable get() = ColorDrawable(Ui.DIM)

    private fun dp(v: Float): Int = Ui.dp(this, v)

    // -----------------------------------------------------------------------
    // Lifecycle
    // -----------------------------------------------------------------------

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.statusBarColor = Ui.BG
        window.navigationBarColor = Ui.BG
        buildUi()
        refreshLangUi()
        refreshContinue()
        updateStatus("Ready — pick a video")
        Net.configure(AppPrefs.proxyUrl(this))
        hideSystemBars()
    }

    override fun onStart() {
        super.onStart()
        Net.configure(AppPrefs.proxyUrl(this))
        startQrServer()
    }

    override fun onStop() {
        stopQrServer()
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        refreshContinue()
        refreshQrView()
    }

    override fun onDestroy() {
        activeCancel?.set(true)
        stopQrServer()
        main.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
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
    // UI construction
    // -----------------------------------------------------------------------

    private fun buildUi() {
        root = FrameLayout(this)
        root.layoutDirection = View.LAYOUT_DIRECTION_LTR
        root.setBackgroundColor(Ui.BG)

        contentWrap = FrameLayout(this)
        contentWrap.layoutDirection = View.LAYOUT_DIRECTION_LTR
        val content = LinearLayout(this)
        content.orientation = LinearLayout.VERTICAL
        content.layoutDirection = View.LAYOUT_DIRECTION_LTR
        content.setBackgroundColor(Ui.BG)
        contentWrap.addView(
            content,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        // ---------- Header ----------
        val header = LinearLayout(this)
        header.orientation = LinearLayout.HORIZONTAL
        header.gravity = Gravity.CENTER_VERTICAL
        header.setPadding(dp(26f), dp(14f), dp(26f), dp(8f))

        val logo = ImageView(this)
        logo.setImageResource(R.mipmap.ic_launcher)
        header.addView(logo, LinearLayout.LayoutParams(dp(38f), dp(38f)))

        val titleCol = LinearLayout(this)
        titleCol.orientation = LinearLayout.VERTICAL
        titleCol.setPadding(dp(12f), 0, 0, 0)
        val appTitle = Ui.tv(this, "NAVA TV", 19f, Ui.BONE, 2)
        appTitle.letterSpacing = 0.16f
        val appSub = Ui.tv(this, "YouTube subtitle translator", 10.5f, Ui.MUTED, 0)
        appSub.letterSpacing = 0.04f
        titleCol.addView(appTitle)
        titleCol.addView(appSub)
        header.addView(titleCol)
        header.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))

        segFa = makeLangPill("fa", "فارسی")
        segEn = makeLangPill("en", "English")
        segTr = makeLangPill("tr", "Türkçe")
        header.addView(segFa, hMargin(0f, 0f))
        header.addView(segEn, hMargin(8f, 0f))
        header.addView(segTr, hMargin(8f, 0f))

        btnSettings = Ui.tv(this, "Settings", 13.5f, Ui.BONE, 1)
        btnSettings.gravity = Gravity.CENTER
        btnSettings.setPadding(dp(16f), dp(9f), dp(16f), dp(9f))
        Ui.styleButton(btnSettings, this, false)
        btnSettings.setOnClickListener { openSettingsDialog() }
        header.addView(btnSettings, hMargin(16f, 0f))

        content.addView(
            header,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        )

        // ---------- Body ----------
        val body = LinearLayout(this)
        body.orientation = LinearLayout.HORIZONTAL
        body.layoutDirection = View.LAYOUT_DIRECTION_LTR
        body.setPadding(dp(26f), dp(6f), dp(26f), dp(4f))

        // Left column — QR "Send from phone" card
        val leftCol = LinearLayout(this)
        leftCol.orientation = LinearLayout.VERTICAL

        val qrCard = LinearLayout(this)
        qrCard.orientation = LinearLayout.VERTICAL
        qrCard.gravity = Gravity.CENTER_HORIZONTAL
        qrCard.setPadding(dp(16f), dp(14f), dp(16f), dp(14f))
        qrCard.background = Ui.rounded(Ui.SURFACE, Ui.STROKE, 20f, this)

        val lblSend = Ui.tv(this, "SEND FROM PHONE", 10.5f, Ui.MUTED, 1)
        lblSend.letterSpacing = 0.14f
        qrCard.addView(lblSend, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        imgQr = ImageView(this)
        imgQr.scaleType = ImageView.ScaleType.FIT_CENTER
        imgQr.setBackgroundDrawable(Ui.rounded(0xFFF2ECE1.toInt(), 0xFFF2ECE1.toInt(), 16f, this))
        imgQr.setPadding(dp(10f), dp(10f), dp(10f), dp(10f))
        val qlp = LinearLayout.LayoutParams(dp(252f), dp(252f))
        qlp.gravity = Gravity.CENTER_HORIZONTAL
        qlp.topMargin = dp(10f)
        qrCard.addView(imgQr, qlp)

        txtQrUrl = Ui.tv(this, "http://…", 15f, Ui.BONE, 1)
        txtQrUrl.gravity = Gravity.CENTER
        txtQrUrl.maxLines = 1
        txtQrUrl.ellipsize = TextUtils.TruncateAt.END
        val ulp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        ulp.topMargin = dp(12f)
        qrCard.addView(txtQrUrl, ulp)

        txtQrHint = Ui.tv(this, "", 11.5f, Ui.MUTED, 0)
        txtQrHint.gravity = Gravity.CENTER
        txtQrHint.setLineSpacing(0f, 1.35f)
        txtQrHint.maxLines = 3
        val hlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        hlp.topMargin = dp(6f)
        qrCard.addView(txtQrHint, hlp)

        leftCol.addView(
            qrCard,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        )
        body.addView(
            leftCol,
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 0.34f)
        )

        // Right column — actions + results
        val rightCol = LinearLayout(this)
        rightCol.orientation = LinearLayout.VERTICAL
        rightCol.setPadding(dp(18f), 0, 0, 0)

        val actions = LinearLayout(this)
        actions.orientation = LinearLayout.HORIZONTAL
        actions.gravity = Gravity.CENTER_VERTICAL
        actions.layoutDirection = View.LAYOUT_DIRECTION_LTR

        btnSearch = makeButton("Search YouTube", true) { openSearchDialog() }
        actions.addView(btnSearch, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        btnPaste = makeButton("Paste link", false) { openLinkDialog() }
        actions.addView(btnPaste, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(10f) })

        btnContinue = makeButton("Continue last video", false) { continueLast() }
        btnContinue.visibility = View.GONE
        actions.addView(btnContinue, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(10f) })

        rightCol.addView(
            actions,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        )

        txtContinueInfo = Ui.tv(this, "", 11.5f, Ui.MUTED, 0)
        txtContinueInfo.maxLines = 1
        txtContinueInfo.ellipsize = TextUtils.TruncateAt.END
        txtContinueInfo.visibility = View.GONE
        val cilp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        cilp.topMargin = dp(8f)
        rightCol.addView(txtContinueInfo, cilp)

        // results area (GridView + welcome/error message)
        val resultsArea = FrameLayout(this)
        val ralp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0)
        ralp.weight = 1f
        ralp.topMargin = dp(12f)

        txtResultsEmpty = TextView(this)
        txtResultsEmpty.setTextColor(Ui.SILVER)
        txtResultsEmpty.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        txtResultsEmpty.typeface = Ui.typeface(this, 0)
        txtResultsEmpty.gravity = Gravity.CENTER
        txtResultsEmpty.setLineSpacing(0f, 1.45f)
        txtResultsEmpty.setPadding(dp(20f), dp(10f), dp(20f), dp(20f))
        resultsArea.addView(
            txtResultsEmpty,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        grid = GridView(this)
        grid.numColumns = 3
        grid.horizontalSpacing = dp(12f)
        grid.verticalSpacing = dp(12f)
        grid.stretchMode = GridView.NO_STRETCH
        grid.selector = ColorDrawable(Color.TRANSPARENT)
        grid.setPadding(0, dp(2f), 0, dp(10f))
        grid.clipToPadding = false
        grid.isVerticalScrollBarEnabled = false
        grid.descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
        grid.adapter = adapter
        grid.visibility = View.GONE
        resultsArea.addView(
            grid,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        rightCol.addView(resultsArea, ralp)

        body.addView(
            rightCol,
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 0.66f)
        )

        content.addView(
            body,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0).apply { weight = 1f }
        )

        // ---------- Footer status ----------
        txtStatus = Ui.tv(this, "", 11.5f, Ui.MUTED, 0)
        txtStatus.maxLines = 1
        txtStatus.ellipsize = TextUtils.TruncateAt.END
        txtStatus.setPadding(dp(28f), dp(4f), dp(28f), dp(12f))
        content.addView(
            txtStatus,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        )

        root.addView(
            contentWrap,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        // ---------- Progress overlay (persistent, toggled) ----------
        progressOverlay = FrameLayout(this)
        progressOverlay.background = overlayDim
        progressOverlay.isClickable = true
        progressOverlay.isFocusable = false
        progressOverlay.descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
        progressOverlay.visibility = View.GONE

        val pCard = LinearLayout(this)
        pCard.orientation = LinearLayout.VERTICAL
        pCard.gravity = Gravity.CENTER
        pCard.setPadding(dp(28f), dp(24f), dp(28f), dp(24f))
        pCard.background = Ui.rounded(Ui.SURFACE, 0xFF2E3540.toInt(), 20f, this)

        progressTitle = Ui.tv(this, "Preparing subtitles", 18f, Ui.BONE, 2)
        progressTitle.gravity = Gravity.CENTER
        pCard.addView(progressTitle, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        progressStatus = Ui.tv(this, "Fetching captions…", 14f, Ui.SILVER, 0)
        progressStatus.gravity = Gravity.CENTER
        progressStatus.setLineSpacing(0f, 1.3f)
        progressStatus.maxLines = 2
        val pslp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        pslp.topMargin = dp(10f)
        pCard.addView(progressStatus, pslp)

        progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal)
        progressBar.max = 100
        progressBar.progress = 0
        progressBar.progressTintList = ColorStateList.valueOf(Ui.MINT)
        progressBar.progressBackgroundTintList = ColorStateList.valueOf(0xFF262B33.toInt())
        val pblp = LinearLayout.LayoutParams(dp(400f), dp(6f))
        pblp.topMargin = dp(16f)
        pblp.gravity = Gravity.CENTER_HORIZONTAL
        pCard.addView(progressBar, pblp)

        btnCancelProgress = Ui.tv(this, "Cancel", 14f, Ui.BONE, 1)
        btnCancelProgress.gravity = Gravity.CENTER
        btnCancelProgress.setPadding(dp(26f), dp(9f), dp(26f), dp(9f))
        Ui.styleButton(btnCancelProgress, this, false)
        btnCancelProgress.setOnClickListener { cancelActiveTranslation() }
        val pclp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        pclp.topMargin = dp(18f)
        pclp.gravity = Gravity.CENTER_HORIZONTAL
        pCard.addView(btnCancelProgress, pclp)

        progressOverlay.addView(
            pCard,
            FrameLayout.LayoutParams(dp(520f), ViewGroup.LayoutParams.WRAP_CONTENT).apply { gravity = Gravity.CENTER }
        )
        root.addView(
            progressOverlay,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        setContentView(root)
        btnSearch.requestFocus()
        showWelcome()
    }

    private fun hMargin(leftDp: Float, rightDp: Float): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ).apply {
            leftMargin = dp(leftDp)
            rightMargin = dp(rightDp)
        }

    private fun makeButton(label: String, primary: Boolean, onClick: () -> Unit): TextView {
        val v = Ui.tv(this, label, 14f, if (primary) Ui.MINT_DARK else Ui.BONE, 1)
        v.gravity = Gravity.CENTER
        v.setPadding(dp(20f), dp(11f), dp(20f), dp(11f))
        Ui.styleButton(v, this, primary)
        v.setOnClickListener { onClick() }
        return v
    }

    private fun makeLangPill(lang: String, label: String): TextView {
        val v = Ui.tv(this, label, 13f, Ui.BONE, 1)
        v.gravity = Gravity.CENTER
        v.setPadding(dp(14f), dp(8f), dp(14f), dp(8f))
        v.setOnClickListener { setTargetLang(lang) }
        return v
    }

    private fun styleLangPill(v: TextView, selected: Boolean) {
        val normal: Drawable
        val focused: Drawable
        if (selected) {
            normal = Ui.rounded(0x269FE3C2, 0xB39FE3C2.toInt(), 12f, this)
            focused = Ui.rounded(0x3D9FE3C2, Ui.MINT, 12f, this)
            v.setTextColor(Ui.MINT)
        } else {
            normal = Ui.rounded(Ui.SURFACE_2, Ui.STROKE, 12f, this)
            focused = Ui.rounded(0xFF242A33.toInt(), Ui.MINT, 12f, this)
            v.setTextColor(Ui.BONE)
        }
        v.background = if (v.isFocused) focused else normal
        v.isFocusable = true
        v.isClickable = true
        v.setOnFocusChangeListener { view, has ->
            view.background = if (has) focused else normal
            view.animate().scaleX(if (has) 1.05f else 1f).scaleY(if (has) 1.05f else 1f).setDuration(110).start()
        }
    }

    private fun refreshLangUi() {
        val cur = AppPrefs.translateTo(this)
        styleLangPill(segFa, cur == "fa")
        styleLangPill(segEn, cur == "en")
        styleLangPill(segTr, cur == "tr")
    }

    private fun setTargetLang(lang: String) {
        AppPrefs.setTranslateTo(this, lang)
        refreshLangUi()
        updateStatus("Subtitle language: ${AppPrefs.langLabel(lang)}")
    }

    private fun showWelcome() {
        if (results.isNotEmpty()) return
        txtResultsEmpty.text = "Search YouTube, paste a link,\nor send one from your phone.\n\nPick a video — Nava TV fetches its captions,\ntranslates them into your language and plays it\nwith synced Vazirmatn subtitles."
        txtResultsEmpty.visibility = View.VISIBLE
        grid.visibility = View.GONE
    }

    private fun updateStatus(text: String) {
        txtStatus.text = text
    }

    private fun refreshContinue() {
        val r = try {
            YouTubeStore.loadCurrent(this)
        } catch (_: Throwable) {
            null
        }
        lastResult = r
        if (r == null || r.cues.isEmpty()) {
            btnContinue.visibility = View.GONE
            txtContinueInfo.visibility = View.GONE
        } else {
            btnContinue.visibility = View.VISIBLE
            txtContinueInfo.visibility = View.VISIBLE
            val src = r.sourceLang.uppercase()
            val dst = r.targetLang.uppercase()
            txtContinueInfo.text = "Last: ${r.title}  ·  ${r.cues.size} lines  ·  $src → $dst"
        }
    }

    // -----------------------------------------------------------------------
    // Overlay helpers
    // -----------------------------------------------------------------------

    private fun syncContentFocus() {
        val blocking = overlays.isNotEmpty() || progressOverlay.visibility == View.VISIBLE
        contentWrap.descendantFocusability = if (blocking) ViewGroup.FOCUS_BLOCK_DESCENDANTS else ViewGroup.FOCUS_AFTER_DESCENDANTS
    }

    private fun showCardOverlay(card: LinearLayout, widthDp: Float, initialFocus: View?): View {
        val overlay = FrameLayout(this)
        overlay.layoutDirection = View.LAYOUT_DIRECTION_LTR
        overlay.background = overlayDim
        overlay.isClickable = true
        overlay.isFocusable = false
        overlay.descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
        val w = minOf(dp(widthDp), (resources.displayMetrics.widthPixels * 0.88f).toInt())
        overlay.addView(
            card,
            FrameLayout.LayoutParams(w, ViewGroup.LayoutParams.WRAP_CONTENT).apply { gravity = Gravity.CENTER }
        )
        root.addView(
            overlay,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
        overlays.add(overlay)
        syncContentFocus()
        val target = initialFocus ?: firstFocusable(card)
        target?.requestFocus()
        return overlay
    }

    private fun firstFocusable(v: View): View? {
        if (v.isFocusable && v.visibility == View.VISIBLE) return v
        if (v is ViewGroup) {
            for (i in 0 until v.childCount) {
                val f = firstFocusable(v.getChildAt(i))
                if (f != null) return f
            }
        }
        return null
    }

    private fun removeOverlay(overlay: View) {
        hideKeyboard()
        overlays.remove(overlay)
        try {
            root.removeView(overlay)
        } catch (_: Throwable) {
        }
        syncContentFocus()
    }

    private fun dismissTopOverlay(): Boolean {
        val top = overlays.lastOrNull() ?: return false
        removeOverlay(top)
        btnSearch.requestFocus()
        return true
    }

    private fun dialogCard(): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(24f), dp(22f), dp(24f), dp(22f))
        background = Ui.rounded(Ui.SURFACE, 0xFF2E3540.toInt(), 20f, this@MainActivity)
        layoutDirection = View.LAYOUT_DIRECTION_LTR
    }

    private fun dialogTitle(text: String): TextView = Ui.tv(this, text, 18f, Ui.BONE, 2).apply {
        gravity = Gravity.CENTER_VERTICAL
    }

    private fun dialogSub(text: String): TextView = Ui.tv(this, text, 12.5f, Ui.MUTED, 0).apply {
        setLineSpacing(0f, 1.35f)
    }

    private fun dialogError(): TextView = Ui.tv(this, "", 12.5f, Ui.AMBER, 0).apply {
        visibility = View.GONE
        setLineSpacing(0f, 1.3f)
    }

    private fun setDialogError(err: TextView, message: String?) {
        if (message.isNullOrEmpty()) {
            err.visibility = View.GONE
            err.text = ""
        } else {
            err.visibility = View.VISIBLE
            err.text = message
        }
    }

    private fun makeInput(hint: String, text: String, uri: Boolean = false): EditText {
        val e = EditText(this)
        e.setTextColor(Ui.BONE)
        e.setHintTextColor(0xFF5D6470.toInt())
        e.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        e.typeface = Ui.typeface(this, 0)
        var type = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        if (uri) type = type or InputType.TYPE_TEXT_VARIATION_URI
        e.inputType = type
        e.setSingleLine(true)
        e.imeOptions = EditorInfo.IME_ACTION_DONE
        e.hint = hint
        e.setText(text)
        e.setSelection(e.text.length)
        e.setPadding(dp(14f), dp(12f), dp(14f), dp(12f))
        val normal = Ui.rounded(0xFF0D0F12.toInt(), Ui.STROKE, 12f, this)
        val focused = Ui.rounded(0xFF0D0F12.toInt(), Ui.MINT, 12f, this)
        e.background = normal
        e.setOnFocusChangeListener { v, has -> v.background = if (has) focused else normal }
        return e
    }

    private fun dialogButtons(cancelLabel: String, okLabel: String, onCancel: () -> Unit, onOk: () -> Unit): LinearLayout {
        val row = LinearLayout(this)
        row.orientation = LinearLayout.HORIZONTAL
        row.gravity = Gravity.END or Gravity.CENTER_VERTICAL
        row.layoutDirection = View.LAYOUT_DIRECTION_LTR
        val cancel = Ui.tv(this, cancelLabel, 14f, Ui.BONE, 1)
        cancel.gravity = Gravity.CENTER
        cancel.setPadding(dp(20f), dp(10f), dp(20f), dp(10f))
        Ui.styleButton(cancel, this, false)
        cancel.setOnClickListener { onCancel() }
        row.addView(cancel)
        val ok = Ui.tv(this, okLabel, 14f, Ui.MINT_DARK, 1)
        ok.gravity = Gravity.CENTER
        ok.setPadding(dp(24f), dp(10f), dp(24f), dp(10f))
        Ui.styleButton(ok, this, true)
        ok.setOnClickListener { onOk() }
        row.addView(ok, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(10f) })
        return row
    }

    private fun keyboard() = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager

    private fun showKeyboard(edit: EditText) {
        main.postDelayed({
            if (isFinishing || isDestroyed) return@postDelayed
            edit.requestFocus()
            try {
                keyboard().showSoftInput(edit, InputMethodManager.SHOW_IMPLICIT)
            } catch (_: Throwable) {
            }
        }, 220)
    }

    private fun hideKeyboard() {
        try {
            val v = currentFocus ?: return
            keyboard().hideSoftInputFromWindow(v.windowToken, 0)
        } catch (_: Throwable) {
        }
    }

    private fun readClipboardText(): String {
        return try {
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val clip = cm.primaryClip ?: return ""
            if (clip.itemCount == 0) return ""
            clip.getItemAt(0).coerceToText(this)?.toString().orEmpty()
        } catch (_: Throwable) {
            ""
        }
    }

    // -----------------------------------------------------------------------
    // Dialogs: message / search / link / settings
    // -----------------------------------------------------------------------

    private fun showMessageDialog(title: String, message: String) {
        val card = dialogCard()
        card.addView(dialogTitle(title))
        val body = Ui.tv(this, message, 14f, Ui.SILVER, 0)
        body.setLineSpacing(0f, 1.4f)
        body.maxLines = 8
        body.ellipsize = TextUtils.TruncateAt.END
        val blp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        blp.topMargin = dp(12f)
        card.addView(body, blp)
        val ok = Ui.tv(this, "OK", 14f, Ui.MINT_DARK, 1)
        ok.gravity = Gravity.CENTER
        ok.setPadding(dp(28f), dp(10f), dp(28f), dp(10f))
        Ui.styleButton(ok, this, true)
        val olp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        olp.topMargin = dp(18f)
        olp.gravity = Gravity.CENTER_HORIZONTAL
        card.addView(ok, olp)
        val overlay = showCardOverlay(card, 520f, ok)
        ok.setOnClickListener {
            removeOverlay(overlay)
            btnSearch.requestFocus()
        }
    }

    private fun openSearchDialog() {
        val card = dialogCard()
        card.addView(dialogTitle("Search YouTube"))
        val sub = dialogSub("Type a video name or topic and press Search.")
        val slp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        slp.topMargin = dp(4f)
        card.addView(sub, slp)
        val edt = makeInput("Search YouTube…", lastQuery)
        val elp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        elp.topMargin = dp(14f)
        card.addView(edt, elp)
        val err = dialogError()
        val erlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        erlp.topMargin = dp(8f)
        card.addView(err, erlp)

        lateinit var overlay: View
        fun submit() {
            val q = edt.text?.toString()?.trim().orEmpty()
            if (q.isEmpty()) {
                setDialogError(err, "Type something to search.")
                return
            }
            lastQuery = q
            removeOverlay(overlay)
            runSearch(q)
        }
        val buttons = dialogButtons("Cancel", "Search", { dismissTopOverlay() }, { submit() })
        val blp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        blp.topMargin = dp(16f)
        card.addView(buttons, blp)
        edt.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE || actionId == EditorInfo.IME_ACTION_SEARCH) {
                submit()
                true
            } else false
        }
        overlay = showCardOverlay(card, 620f, edt)
        showKeyboard(edt)
    }

    private fun openLinkDialog() {
        val card = dialogCard()
        card.addView(dialogTitle("Open YouTube link"))
        val sub = dialogSub("Paste or type a youtube.com/watch, youtu.be, /shorts/ or /live/ link.")
        val slp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        slp.topMargin = dp(4f)
        card.addView(sub, slp)
        val edt = makeInput("https://www.youtube.com/watch?v=…", "", uri = true)
        val elp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        elp.topMargin = dp(14f)
        card.addView(edt, elp)
        val err = dialogError()
        val erlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        erlp.topMargin = dp(8f)
        card.addView(err, erlp)

        lateinit var overlay: View
        fun submit() {
            val text = edt.text?.toString()?.trim().orEmpty()
            val id = YouTubeCaptions.extractVideoIdFromText(text)
            if (id == null) {
                setDialogError(err, "That doesn't look like a YouTube link.")
                return
            }
            removeOverlay(overlay)
            startTranslation("https://www.youtube.com/watch?v=$id")
        }

        val row = LinearLayout(this)
        row.orientation = LinearLayout.HORIZONTAL
        row.gravity = Gravity.CENTER_VERTICAL
        row.layoutDirection = View.LAYOUT_DIRECTION_LTR
        val paste = Ui.tv(this, "Paste from clipboard", 13.5f, Ui.BONE, 1)
        paste.gravity = Gravity.CENTER
        paste.setPadding(dp(16f), dp(10f), dp(16f), dp(10f))
        Ui.styleButton(paste, this, false)
        paste.setOnClickListener {
            val clip = readClipboardText().trim()
            if (clip.isEmpty()) {
                setDialogError(err, "Clipboard is empty.")
            } else {
                edt.setText(clip)
                edt.setSelection(edt.text.length)
                setDialogError(err, if (YouTubeCaptions.extractVideoIdFromText(clip) == null) "No YouTube link found in the clipboard text." else null)
            }
        }
        row.addView(paste)
        row.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        val cancel = Ui.tv(this, "Cancel", 14f, Ui.BONE, 1)
        cancel.gravity = Gravity.CENTER
        cancel.setPadding(dp(20f), dp(10f), dp(20f), dp(10f))
        Ui.styleButton(cancel, this, false)
        cancel.setOnClickListener { dismissTopOverlay() }
        row.addView(cancel)
        val ok = Ui.tv(this, "Translate", 14f, Ui.MINT_DARK, 1)
        ok.gravity = Gravity.CENTER
        ok.setPadding(dp(24f), dp(10f), dp(24f), dp(10f))
        Ui.styleButton(ok, this, true)
        ok.setOnClickListener { submit() }
        row.addView(ok, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(10f) })

        val blp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        blp.topMargin = dp(16f)
        card.addView(row, blp)
        edt.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE || actionId == EditorInfo.IME_ACTION_GO) {
                submit()
                true
            } else false
        }
        overlay = showCardOverlay(card, 640f, edt)
        // if there is already a YouTube link on the clipboard, offer it right away
        val clip = readClipboardText()
        if (YouTubeCaptions.extractVideoIdFromText(clip) != null && edt.text.isNullOrEmpty()) {
            edt.setText(clip)
            edt.setSelection(edt.text.length)
        }
        showKeyboard(edt)
    }

    private fun openSettingsDialog() {
        val card = dialogCard()
        card.addView(dialogTitle("Settings"))

        val langLbl = Ui.tv(this, "SUBTITLE LANGUAGE", 10.5f, Ui.MUTED, 1)
        langLbl.letterSpacing = 0.1f
        val llp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        llp.topMargin = dp(14f)
        card.addView(langLbl, llp)

        val langRow = LinearLayout(this)
        langRow.orientation = LinearLayout.HORIZONTAL
        langRow.layoutDirection = View.LAYOUT_DIRECTION_LTR
        val mLocal = ArrayList<Pair<String, TextView>>()
        for ((code, label) in listOf("fa" to "فارسی", "en" to "English", "tr" to "Türkçe")) {
            val b = Ui.tv(this, label, 13.5f, Ui.BONE, 1)
            b.gravity = Gravity.CENTER
            b.setPadding(dp(18f), dp(9f), dp(18f), dp(9f))
            b.setOnClickListener {
                setTargetLang(code)
                for ((c, v) in mLocal) styleLangPill(v, c == AppPrefs.translateTo(this@MainActivity))
            }
            langRow.addView(b, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                rightMargin = if (code != "tr") dp(8f) else 0
            })
            mLocal.add(Pair(code, b))
        }
        for ((c, v) in mLocal) styleLangPill(v, c == AppPrefs.translateTo(this))
        val lrlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lrlp.topMargin = dp(8f)
        card.addView(langRow, lrlp)

        val keyLbl = Ui.tv(this, "GEMINI API KEY (OPTIONAL)", 10.5f, Ui.MUTED, 1)
        keyLbl.letterSpacing = 0.1f
        val klp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        klp.topMargin = dp(16f)
        card.addView(keyLbl, klp)
        val edtKey = makeInput("Free key from aistudio.google.com/apikey", AppPrefs.geminiKey(this))
        val eklp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        eklp.topMargin = dp(8f)
        card.addView(edtKey, eklp)

        val proxyLbl = Ui.tv(this, "PROXY (OPTIONAL)", 10.5f, Ui.MUTED, 1)
        proxyLbl.letterSpacing = 0.1f
        val plp2 = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        plp2.topMargin = dp(14f)
        card.addView(proxyLbl, plp2)
        val edtProxy = makeInput("http://host:port  or  socks5://host:port", AppPrefs.proxyUrl(this), uri = true)
        val eplp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        eplp.topMargin = dp(8f)
        card.addView(edtProxy, eplp)

        val hint = Ui.tv(
            this,
            "Gemini is tried first when a key is set (batched subtitle requests); otherwise the free chain: Google → Google dict → MyMemory → Lingva. Proxy accepts HTTP/HTTPS/SOCKS5 URLs and tg://socks links.",
            11.5f, Ui.MUTED, 0
        )
        hint.setLineSpacing(0f, 1.35f)
        hint.maxLines = 4
        val hlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        hlp.topMargin = dp(12f)
        card.addView(hint, hlp)

        val err = dialogError()
        val erlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        erlp.topMargin = dp(8f)
        card.addView(err, erlp)

        lateinit var overlay: View
        fun save() {
            val proxyText = edtProxy.text?.toString()?.trim().orEmpty()
            if (proxyText.isNotEmpty() && ProxySettings.parse(proxyText) == null) {
                setDialogError(err, "Proxy URL not understood — use http://host:port or socks5://host:port.")
                return
            }
            val keyText = edtKey.text?.toString()?.trim().orEmpty()
            val keyChanged = keyText != AppPrefs.geminiKey(this)
            AppPrefs.setGeminiKey(this, keyText)
            AppPrefs.setProxyUrl(this, proxyText)
            if (keyChanged) OnlineTranslator.setGeminiKeyChanged()
            Net.configure(proxyText)
            removeOverlay(overlay)
            updateStatus("Settings saved")
            btnSettings.requestFocus()
        }
        val buttons = dialogButtons("Cancel", "Save", { dismissTopOverlay() }, { save() })
        val blp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        blp.topMargin = dp(16f)
        card.addView(buttons, blp)
        overlay = showCardOverlay(card, 680f, edtKey)
        showKeyboard(edtKey)
    }

    // -----------------------------------------------------------------------
    // Search
    // -----------------------------------------------------------------------

    private fun runSearch(query: String) {
        val token = Any()
        searchToken = token
        Net.configure(AppPrefs.proxyUrl(this))
        showResultsMessage("Searching “$query”…")
        updateStatus("Searching YouTube for “$query”…")
        Thread({
            var items: List<VideoItem>? = null
            var errMsg: String? = null
            try {
                items = YouTubeSearch.search(query)
            } catch (t: Throwable) {
                errMsg = t.message ?: t.javaClass.simpleName
            }
            val got = items
            val err = errMsg
            main.post {
                if (searchToken !== token || isFinishing || isDestroyed) return@post
                if (got != null) {
                    applyResults(got)
                } else {
                    results = emptyList()
                    adapter.notifyDataSetChanged()
                    showResultsMessage("Search failed — ${err ?: "network error"}.\nPress Search YouTube to try again.")
                    updateStatus("Search failed — check the internet connection or proxy")
                }
            }
        }, "nava-tv-search").start()
    }

    private fun showResultsMessage(text: String) {
        txtResultsEmpty.text = text
        txtResultsEmpty.visibility = View.VISIBLE
        grid.visibility = View.GONE
    }

    private fun applyResults(items: List<VideoItem>) {
        results = items
        adapter.notifyDataSetChanged()
        if (items.isEmpty()) {
            showResultsMessage("No results found. Try different words.")
            updateStatus("No results")
        } else {
            txtResultsEmpty.visibility = View.GONE
            grid.visibility = View.VISIBLE
            grid.setSelection(0)
            updateStatus("${items.size} results — pick a video")
            grid.post { grid.requestFocus() }
        }
    }

    private fun onVideoPicked(item: VideoItem) {
        startTranslation("https://www.youtube.com/watch?v=${item.videoId}")
    }

    // -----------------------------------------------------------------------
    // Translation flow
    // -----------------------------------------------------------------------

    private fun startTranslation(input: String) {
        val videoId = YouTubeCaptions.extractVideoIdFromText(input)
        if (videoId == null) {
            showMessageDialog("Invalid link", "That doesn't look like a YouTube link.")
            return
        }
        activeCancel?.set(true)
        val cancel = AtomicBoolean(false)
        activeCancel = cancel
        busy = true
        Net.configure(AppPrefs.proxyUrl(this))
        val target = AppPrefs.translateTo(this)
        updateStatus("Starting…")
        progressTitle.text = "Preparing subtitles"
        updateProgress(0, "Fetching captions…")
        showProgress()
        Thread({
            var ok: YouTubeStore.Result? = null
            var errMsg: String? = null
            try {
                ok = TranslationPipeline.run(this, videoId, target, cancel) { p ->
                    main.post {
                        if (!cancel.get() && !isFinishing && !isDestroyed && progressOverlay.visibility == View.VISIBLE) {
                            updateProgress(p.percent, p.status)
                        }
                    }
                }
            } catch (t: Throwable) {
                errMsg = t.message ?: t.javaClass.simpleName
            }
            if (cancel.get()) return@Thread
            val res = ok
            val err = errMsg
            main.post {
                if (cancel.get() || isFinishing || isDestroyed) return@post
                busy = false
                hideProgress()
                if (res != null) {
                    lastResult = res
                    refreshContinue()
                    updateStatus("Ready — ${res.cues.size} lines · ${res.sourceLang.uppercase()} → ${res.targetLang.uppercase()}")
                    launchPlayer(res.videoId)
                } else {
                    updateStatus("Could not prepare this video")
                    showMessageDialog("Couldn't prepare subtitles", err ?: "Unknown error")
                }
            }
        }, "nava-tv-pipeline").start()
    }

    private fun cancelActiveTranslation() {
        activeCancel?.set(true)
        busy = false
        hideProgress()
        updateStatus("Cancelled")
        btnSearch.requestFocus()
    }

    private fun showProgress() {
        progressOverlay.visibility = View.VISIBLE
        syncContentFocus()
        btnCancelProgress.requestFocus()
    }

    private fun hideProgress() {
        progressOverlay.visibility = View.GONE
        syncContentFocus()
    }

    private fun updateProgress(percent: Int, status: String) {
        progressBar.progress = percent.coerceIn(0, 100)
        progressStatus.text = status
    }

    private fun continueLast() {
        val r = lastResult ?: try {
            YouTubeStore.loadCurrent(this)
        } catch (_: Throwable) {
            null
        }
        if (r == null) {
            showMessageDialog("Nothing yet", "Translate a video first — then it appears here.")
            return
        }
        lastResult = r
        launchPlayer(r.videoId)
    }

    private fun launchPlayer(videoId: String) {
        try {
            startActivity(Intent(this, YouTubePlayerActivity::class.java).putExtra("videoId", videoId))
        } catch (t: Throwable) {
            showMessageDialog("Couldn't open the player", t.message ?: t.javaClass.simpleName)
        }
    }

    // -----------------------------------------------------------------------
    // QR sender (phone → TV over local Wi-Fi)
    // -----------------------------------------------------------------------

    private fun deviceName(): String {
        val model = try {
            Build.MODEL?.trim().orEmpty()
        } catch (_: Throwable) {
            ""
        }
        return model.ifEmpty { "Android TV" }
    }

    private fun startQrServer() {
        if (qrServer != null) {
            refreshQrView()
            return
        }
        val srv = QrSendServer(
            preferredPort = QrWebPage.DEFAULT_PORT,
            htmlProvider = { QrWebPage.buildMobileHtml(deviceName(), AppPrefs.translateTo(this)) },
            onSend = { req -> handleQrSend(req) }
        )
        try {
            qrPort = srv.start()
            qrServer = srv
        } catch (_: Throwable) {
            qrServer = null
            qrPort = 0
        }
        refreshQrView()
    }

    private fun stopQrServer() {
        try {
            qrServer?.stop()
        } catch (_: Throwable) {
        }
        qrServer = null
        qrPort = 0
    }

    private fun refreshQrView() {
        val ip = LanAddress.currentIpv4()
        val port = qrServer?.port ?: 0
        if (ip != null && port > 0) {
            val url = "http://$ip:$port/"
            txtQrUrl.text = url
            txtQrHint.text = "Scan with your phone camera on the same Wi-Fi, paste a YouTube link and tap Send to TV."
            val px = dp(232f).coerceAtLeast(256)
            val bmp: Bitmap? = QrBitmap.render(url, px)
            if (bmp != null) {
                imgQr.setImageBitmap(bmp)
                imgQr.visibility = View.VISIBLE
            } else {
                imgQr.visibility = View.INVISIBLE
            }
        } else {
            imgQr.setImageBitmap(null)
            imgQr.visibility = View.INVISIBLE
            txtQrUrl.text = "Not connected to Wi-Fi"
            txtQrHint.text = "Connect the TV to Wi-Fi to send links from your phone. Search and Paste link still work."
        }
    }

    private fun handleQrSend(req: QrSendRequest): String {
        val id = YouTubeCaptions.extractVideoIdFromText(req.url)
            ?: return JSONObject().put("ok", false).put("error", "That doesn't look like a YouTube link.").toString()
        val lang = QrWebPage.normalizeLang(req.lang)
        if (lang != null) AppPrefs.setTranslateTo(this, lang)
        main.post {
            if (isFinishing || isDestroyed) return@post
            refreshLangUi()
            updateStatus("Link received from phone — preparing…")
            startTranslation("https://www.youtube.com/watch?v=$id")
        }
        return JSONObject().put("ok", true).put("videoId", id).toString()
    }

    // -----------------------------------------------------------------------
    // Keys
    // -----------------------------------------------------------------------

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN) {
            when (event.keyCode) {
                KeyEvent.KEYCODE_BACK -> {
                    if (dismissTopOverlay()) return true
                    if (progressOverlay.visibility == View.VISIBLE) return true
                    finish()
                    return true
                }
                KeyEvent.KEYCODE_MENU -> {
                    if (event.repeatCount == 0 && overlays.isEmpty() && progressOverlay.visibility != View.VISIBLE) {
                        openSettingsDialog()
                    }
                    return true
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    // -----------------------------------------------------------------------
    // Search results grid adapter
    // -----------------------------------------------------------------------

    private fun gridColumnWidthPx(): Int {
        val dm = resources.displayMetrics
        val bodyW = dm.widthPixels - dp(26f) * 2
        val rightW = (bodyW * 0.66f).toInt() - dp(18f)
        val cols = 3
        return ((rightW - dp(12f) * (cols - 1)) / cols).coerceAtLeast(dp(120f))
    }

    inner class VideoAdapter : BaseAdapter() {
        override fun getCount(): Int = results.size
        override fun getItem(position: Int): Any = results[position]
        override fun getItemId(position: Int): Long = position.toLong()

        override fun getView(position: Int, convertView: View?, parent: ViewGroup?): View {
            val item = results[position]
            val ctx = this@MainActivity
            val colW = gridColumnWidthPx()
            val thumbH = (colW * 9f / 16f).toInt().coerceAtLeast(dp(64f))

            val card = LinearLayout(ctx)
            card.orientation = LinearLayout.VERTICAL
            card.layoutDirection = View.LAYOUT_DIRECTION_LTR
            card.layoutParams = AbsListView.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            card.setPadding(dp(8f), dp(8f), dp(8f), dp(10f))
            card.descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS

            val normal = Ui.rounded(Ui.SURFACE, Ui.STROKE, 16f, ctx)
            val focused = Ui.rounded(0xFF1E232B.toInt(), Ui.MINT, 16f, ctx)
            card.background = normal
            card.isFocusable = true
            card.isClickable = true
            card.setOnFocusChangeListener { view, has ->
                view.background = if (has) focused else normal
                view.animate().scaleX(if (has) 1.03f else 1f).scaleY(if (has) 1.03f else 1f).setDuration(110).start()
            }

            val thumbFrame = FrameLayout(ctx)
            thumbFrame.layoutDirection = View.LAYOUT_DIRECTION_LTR
            val iv = ImageView(ctx)
            iv.scaleType = ImageView.ScaleType.CENTER_CROP
            iv.setBackgroundColor(0xFF0E1013.toInt())
            thumbFrame.addView(
                iv,
                FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            )
            ThumbLoader.load(item.videoId, iv)

            if (item.duration.isNotEmpty()) {
                val dur = Ui.tv(ctx, item.duration, 11f, Ui.BONE, 1)
                dur.gravity = Gravity.CENTER
                dur.setPadding(dp(6f), dp(2f), dp(6f), dp(2f))
                dur.background = Ui.rounded(0xCC000000.toInt(), 0, 6f, ctx)
                val dlp = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
                dlp.gravity = Gravity.BOTTOM or Gravity.END
                dlp.setMargins(dp(6f), dp(6f), dp(6f), dp(6f))
                thumbFrame.addView(dur, dlp)
            }
            card.addView(
                thumbFrame,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, thumbH)
            )

            val title = Ui.tv(ctx, item.title, 13f, Ui.BONE, 1)
            title.gravity = Gravity.TOP
            title.maxLines = 2
            title.ellipsize = TextUtils.TruncateAt.END
            title.setLineSpacing(0f, 1.08f)
            val tlp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            tlp.topMargin = dp(8f)
            card.addView(title, tlp)

            val meta = StringBuilder()
            if (item.channel.isNotEmpty()) meta.append(item.channel)
            if (item.views.isNotEmpty()) {
                if (meta.isNotEmpty()) meta.append(" · ")
                meta.append(item.views)
            }
            val sub = Ui.tv(ctx, meta.toString().ifEmpty { "YouTube" }, 10.5f, Ui.MUTED, 0)
            sub.maxLines = 1
            sub.ellipsize = TextUtils.TruncateAt.END
            val slp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            slp.topMargin = dp(4f)
            card.addView(sub, slp)

            card.setOnClickListener { onVideoPicked(item) }
            return card
        }
    }
}
