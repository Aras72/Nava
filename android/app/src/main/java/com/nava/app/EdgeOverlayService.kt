package com.nava.app

import android.Manifest
import android.animation.ValueAnimator
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import java.util.concurrent.Executors
import kotlin.math.abs
import kotlin.math.sqrt

/**
 * Forever-on foreground service that owns the slim floating edge handle:
 *  - collapsed: a small dark pill clinging to the left/right screen edge (drag vertically,
 *    snaps to the nearest edge, long-press opens Nava)
 *  - tap: expands to a compact dark pill with three crisp buttons:
 *      Mic  — offline dictation (copy + auto-paste when Accessibility is enabled)
 *      Tr   — offline voice translation to the chosen "Translate To" language
 *      CC   — toggle live subtitles over YouTube (starts the MediaProjection consent flow)
 *  - amber pulse while listening, spinner while transcribing / translating
 */
class EdgeOverlayService : Service() {

    companion object {
        const val ACTION_START = "com.nava.app.action.EDGE_START"
        const val ACTION_STOP = "com.nava.app.action.EDGE_STOP"
        private const val CHANNEL_ID = "nava_edge"
        private const val NOTIF_ID = 101
        private const val MODE_IDLE = 0
        private const val MODE_REC_MIC = 1
        private const val MODE_REC_TR = 2
        private const val MODE_BUSY = 3

        // Recording limits live in RecordingConfig (JVM-tested): a 10-minute safety cap,
        // 6 s of silence after speech and 8 s of initial silence. A tap on Mic/Tr stops
        // recording immediately at any time.

        @Volatile
        var running = false
            private set
    }

    private lateinit var wm: WindowManager
    private lateinit var root: FrameLayout
    private lateinit var handleView: FrameLayout
    private lateinit var handleAccent: View
    private lateinit var panelView: LinearLayout
    private lateinit var btnMic: FrameLayout
    private lateinit var btnTr: FrameLayout
    private lateinit var btnCc: FrameLayout
    private lateinit var imgMic: ImageView
    private lateinit var imgTr: ImageView
    private lateinit var imgCc: ImageView
    private lateinit var statusText: TextView
    private lateinit var statusSpinner: ProgressBar

    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()

    private var lp: WindowManager.LayoutParams? = null
    private var attached = false
    private var expanded = false
    private var sideRight = true
    private var screenW = 0
    private var screenH = 0
    // Safe margins in the current rotation (system bars + display cutout), in pixels.
    private var safeLeft = 0
    private var safeRight = 0
    private var safeTop = 0
    private var safeBottom = 0

    private var mode = MODE_IDLE
    @Volatile
    private var recordStop = false
    private var recordThread: Thread? = null
    private var pulse: ValueAnimator? = null
    private var collapsePending: Runnable? = null
    private var recStartedAt = 0L

    // Live elapsed-time label while recording ("Listening… 0:42"), so a long dictation is
    // visibly still running and the user knows when the generous cap was reached.
    private val recTimer = object : Runnable {
        override fun run() {
            if (mode != MODE_REC_MIC && mode != MODE_REC_TR) return
            if (recordStop) return
            val elapsed = SystemClock.uptimeMillis() - recStartedAt
            showBusy("Listening… " + RecordingConfig.formatElapsed(elapsed), spinner = false)
            main.postDelayed(this, 500)
        }
    }

    private var downRawX = 0f
    private var downRawY = 0f
    private var startX = 0
    private var startY = 0
    private var moved = false
    private var downTime = 0L

    override fun onCreate() {
        super.onCreate()
        wm = getSystemService(WINDOW_SERVICE) as WindowManager
        updateScreenMetrics()
        createChannel()
        buildOverlay()
        running = true
    }

    override fun onBind(intent: Intent?): IBinder? = null

    // -----------------------------------------------------------------------
    // Rotation / screen-size changes
    // -----------------------------------------------------------------------

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        handleScreenChanged()
        // Some devices update WindowMetrics a beat after the callback: re-check once.
        main.postDelayed({ handleScreenChanged() }, 250)
    }

    /**
     * Recompute the real screen bounds after a rotation and re-snap the handle (or the
     * expanded panel) cleanly onto the chosen edge, keeping its relative vertical position
     * inside the new safe area — never leaving it stranded mid-screen on stale metrics.
     */
    private fun handleScreenChanged() {
        val p = lp ?: return
        val oldH = screenH
        updateScreenMetrics()
        if (!attached) return
        val visible = if (expanded) panelView else handleView
        val w = visible.width.takeIf { it > 0 } ?: root.width.takeIf { it > 0 } ?: dp(20f)
        val h = visible.height.takeIf { it > 0 } ?: root.height.takeIf { it > 0 } ?: dp(76f)
        val frac = if (oldH > 0) (p.y.toFloat() / oldH).coerceIn(0f, 1f) else 0.42f
        val targetX = edgeX(w)
        val targetY = (frac * screenH).toInt().coerceIn(minY(), maxY(h, dp(12f)))
        if (p.x != targetX || p.y != targetY) {
            p.x = targetX
            p.y = targetY
            moved = false
            safeUpdate()
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopSelfCleanly()
                return START_NOT_STICKY
            }
            else -> {
                if (!enterForeground()) {
                    stopSelf()
                    return START_NOT_STICKY
                }
                showOverlay()
                return START_STICKY
            }
        }
    }

    override fun onDestroy() {
        running = false
        recordStop = true
        main.removeCallbacks(recTimer)
        cancelPulse()
        cancelCollapse()
        worker.shutdownNow()
        if (attached) {
            try {
                wm.removeView(root)
            } catch (_: Exception) {
            }
            attached = false
        }
        super.onDestroy()
    }

    // -----------------------------------------------------------------------
    // Foreground notification
    // -----------------------------------------------------------------------

    private fun createChannel() {
        val nm = getSystemService(NotificationManager::class.java)
        val ch = NotificationChannel(CHANNEL_ID, "Edge handle", NotificationManager.IMPORTANCE_LOW)
        ch.description = "Keeps the floating Nava edge handle running"
        ch.setShowBadge(false)
        nm.createNotificationChannel(ch)
    }

    private fun buildNotification(): Notification {
        val open = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1,
            Intent(this, EdgeOverlayService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_nava)
            .setContentTitle("Nava edge handle")
            .setContentText("Tap the handle on your screen edge to dictate or translate")
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(R.drawable.ic_stat_nava, "Stop", stop)
            .build()
    }

    private fun enterForeground(): Boolean {
        val notif = buildNotification()
        return try {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                    NOTIF_ID, notif,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
                )
            } else if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
            } else {
                startForeground(NOTIF_ID, notif)
            }
            true
        } catch (e: Exception) {
            // Android 14+ rejects a microphone-type FGS when RECORD_AUDIO is not granted yet.
            try {
                if (Build.VERSION.SDK_INT >= 34) {
                    startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
                    true
                } else {
                    false
                }
            } catch (e2: Exception) {
                false
            }
        }
    }

    private fun stopSelfCleanly() {
        recordStop = true
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Exception) {
        }
        stopSelf()
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    private fun dp(v: Float): Int = (v * resources.displayMetrics.density + 0.5f).toInt()

    @Suppress("DEPRECATION")
    private fun updateScreenMetrics() {
        safeLeft = 0
        safeRight = 0
        safeTop = 0
        safeBottom = 0
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                val metrics = wm.currentWindowMetrics
                val b = metrics.bounds
                screenW = b.width()
                screenH = b.height()
                try {
                    // System bars + display cutout in the current rotation. Not available on
                    // every API 30 device for a non-activity context (fixed in API 31+).
                    val safe = metrics.windowInsets.getInsets(
                        WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                    )
                    safeLeft = safe.left.coerceAtLeast(0)
                    safeRight = safe.right.coerceAtLeast(0)
                    safeTop = safe.top.coerceAtLeast(0)
                    safeBottom = safe.bottom.coerceAtLeast(0)
                } catch (_: Throwable) {
                }
            } else {
                val dm = resources.displayMetrics
                screenW = dm.widthPixels
                screenH = dm.heightPixels
                try {
                    val real = android.util.DisplayMetrics()
                    wm.defaultDisplay.getRealMetrics(real)
                    if (real.widthPixels > 0 && real.heightPixels > 0) {
                        screenW = real.widthPixels
                        screenH = real.heightPixels
                    }
                } catch (_: Throwable) {
                }
            }
        } catch (_: Exception) {
            val dm = resources.displayMetrics
            screenW = dm.widthPixels
            screenH = dm.heightPixels
        }
        if (screenW <= 0) screenW = 1080
        if (screenH <= 0) screenH = 1920
        safeLeft = safeLeft.coerceIn(0, screenW / 4)
        safeRight = safeRight.coerceIn(0, screenW / 4)
        safeTop = safeTop.coerceIn(0, screenH / 6)
        safeBottom = safeBottom.coerceIn(0, screenH / 6)
    }

    /** X of the overlay when it is flush with the chosen edge, inside the safe margins. */
    private fun edgeX(width: Int): Int =
        if (sideRight) (screenW - width - safeRight).coerceAtLeast(safeLeft) else safeLeft

    private fun minY(): Int = safeTop + dp(8f)

    private fun maxY(height: Int, extraBottom: Int = dp(8f)): Int =
        (screenH - safeBottom - height - extraBottom).coerceAtLeast(minY())

    private fun safeUpdate() {
        val p = lp ?: return
        try {
            wm.updateViewLayout(root, p)
        } catch (_: Exception) {
        }
    }

    private fun circleDrawable(color: Int): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(color)
    }

    // -----------------------------------------------------------------------
    // Overlay construction
    // -----------------------------------------------------------------------

    private fun buildOverlay() {
        root = FrameLayout(this)

        // Collapsed edge handle: 20dp x 76dp dark pill with a slim amber accent.
        handleView = FrameLayout(this)
        val handleBg = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(11f).toFloat()
            setColor(Color.parseColor("#D914161A"))
            setStroke(dp(1f), Color.parseColor("#33F2ECE1"))
        }
        handleView.background = handleBg
        handleAccent = View(this)
        handleAccent.background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(1.5f).toFloat()
            setColor(Ui.AMBER)
        }
        handleView.addView(handleAccent, FrameLayout.LayoutParams(dp(3f), dp(30f), Gravity.CENTER))
        handleView.contentDescription = "Nava edge handle"
        root.addView(handleView, FrameLayout.LayoutParams(dp(20f), dp(76f)))
        handleView.setOnTouchListener { _, e -> onHandleTouch(e) }

        // With FLAG_WATCH_OUTSIDE_TOUCH, a tap anywhere else on screen arrives here as
        // ACTION_OUTSIDE (and still goes through to the app underneath): collapse immediately.
        root.setOnTouchListener { _, e ->
            if (e.actionMasked == MotionEvent.ACTION_OUTSIDE) {
                if (expanded && mode == MODE_IDLE) collapse()
                true
            } else {
                false
            }
        }

        // Keep the pill flush with the chosen screen edge whenever its size changes
        // (collapsed handle <-> expanded panel) without fighting an active drag.
        root.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            val p = lp ?: return@addOnLayoutChangeListener
            if (moved) return@addOnLayoutChangeListener
            val w = root.width
            if (w > 0) {
                val targetX = edgeX(w)
                if (p.x != targetX) {
                    p.x = targetX
                    safeUpdate()
                }
            }
        }

        // Expanded mini-pill: Mic / Tr / CC + status.
        panelView = LinearLayout(this)
        panelView.orientation = LinearLayout.HORIZONTAL
        panelView.gravity = Gravity.CENTER_VERTICAL
        panelView.background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(27f).toFloat()
            setColor(Color.parseColor("#EB14161A"))
            setStroke(dp(1f), Color.parseColor("#33E2C799"))
        }
        panelView.setPadding(dp(6f), dp(6f), dp(8f), dp(6f))
        panelView.visibility = View.GONE
        // Tapping the panel background (not a button) while idle collapses it as well.
        panelView.setOnClickListener {
            if (expanded && mode == MODE_IDLE) collapse()
        }

        val mic = makeRoundButton(R.drawable.ic_mic_action, "Dictate")
        btnMic = mic.first
        imgMic = mic.second
        val tr = makeRoundButton(R.drawable.ic_translate_action, "Voice translate")
        btnTr = tr.first
        imgTr = tr.second
        val cc = makeRoundButton(R.drawable.ic_cc_action, "Live subtitles")
        btnCc = cc.first
        imgCc = cc.second

        panelView.addView(btnMic, LinearLayout.LayoutParams(dp(44f), dp(44f)))
        panelView.addView(btnTr, LinearLayout.LayoutParams(dp(44f), dp(44f)).apply { marginStart = dp(4f) })
        panelView.addView(btnCc, LinearLayout.LayoutParams(dp(44f), dp(44f)).apply { marginStart = dp(4f) })

        statusSpinner = ProgressBar(this, null, android.R.attr.progressBarStyleSmall)
        statusSpinner.indeterminateTintList = ColorStateList.valueOf(Ui.AMBER)
        statusSpinner.visibility = View.GONE
        panelView.addView(statusSpinner, LinearLayout.LayoutParams(dp(18f), dp(18f)).apply { marginStart = dp(6f) })

        statusText = TextView(this)
        statusText.setTextColor(Ui.BONE)
        statusText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
        statusText.maxLines = 2
        statusText.maxWidth = dp(170f)
        statusText.ellipsize = TextUtils.TruncateAt.END
        statusText.visibility = View.GONE
        statusText.setPadding(dp(6f), 0, dp(4f), 0)
        panelView.addView(
            statusText,
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT)
        )

        root.addView(
            panelView,
            FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT)
        )

        btnMic.setOnClickListener { openPanel(); onMicOrTranslate(MODE_REC_MIC) }
        btnTr.setOnClickListener { openPanel(); onMicOrTranslate(MODE_REC_TR) }
        btnCc.setOnClickListener { toggleLive() }

        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
            PixelFormat.TRANSLUCENT
        )
        params.gravity = Gravity.TOP or Gravity.START
        val prefs = AppPrefs.get(this)
        sideRight = prefs.getBoolean("edge_right", true)
        val frac = prefs.getFloat("edge_frac", 0.42f)
        params.y = (screenH * frac).toInt().coerceIn(minY(), maxY(dp(76f), dp(20f)))
        params.x = edgeX(dp(20f))
        lp = params

        updateButtonStates()
    }

    private fun makeRoundButton(iconRes: Int, label: String): Pair<FrameLayout, ImageView> {
        val box = FrameLayout(this)
        val iv = ImageView(this)
        iv.setImageResource(iconRes)
        iv.imageTintList = ColorStateList.valueOf(Ui.BONE)
        box.addView(iv, FrameLayout.LayoutParams(dp(19f), dp(19f), Gravity.CENTER))
        box.contentDescription = label
        box.background = circleDrawable(Color.parseColor("#1FFFFFFF"))
        return Pair(box, iv)
    }

    private fun showOverlay() {
        val p = lp ?: return
        // Fresh metrics: the service may start (or restart) while already in landscape.
        updateScreenMetrics()
        val visible = if (expanded) panelView else handleView
        val w = visible.width.takeIf { it > 0 } ?: dp(20f)
        val h = visible.height.takeIf { it > 0 } ?: root.height.takeIf { it > 0 } ?: dp(76f)
        p.x = edgeX(w)
        p.y = p.y.coerceIn(minY(), maxY(h, dp(20f)))
        if (!attached) {
            try {
                wm.addView(root, p)
                attached = true
            } catch (e: Exception) {
                Toast.makeText(this, "Overlay permission is needed for the edge handle", Toast.LENGTH_LONG).show()
                stopSelfCleanly()
            }
        } else {
            safeUpdate()
        }
    }

    // -----------------------------------------------------------------------
    // Handle touch: drag (snap to nearest edge) / tap (expand) / long-press (open app)
    // -----------------------------------------------------------------------

    private fun onHandleTouch(e: MotionEvent): Boolean {
        val p = lp ?: return false
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downRawX = e.rawX
                downRawY = e.rawY
                startX = p.x
                startY = p.y
                moved = false
                downTime = SystemClock.uptimeMillis()
                cancelCollapse()
                handleView.alpha = 0.85f
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = e.rawX - downRawX
                val dy = e.rawY - downRawY
                if (abs(dx) > dp(6f) || abs(dy) > dp(6f)) moved = true
                if (moved) {
                    p.x = (startX + dx).toInt()
                        .coerceIn(safeLeft, (screenW - dp(20f) - safeRight).coerceAtLeast(safeLeft))
                    p.y = (startY + dy).toInt().coerceIn(minY(), maxY(dp(76f), dp(8f)))
                    safeUpdate()
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                handleView.alpha = 1f
                if (moved) {
                    snapToEdge()
                } else {
                    val held = SystemClock.uptimeMillis() - downTime
                    if (e.actionMasked == MotionEvent.ACTION_UP && held >= 550L) {
                        openMainApp()
                    } else {
                        toggleExpanded()
                    }
                }
                return true
            }
            else -> return false
        }
    }

    private fun snapToEdge() {
        val p = lp ?: return
        val w = root.width.coerceAtLeast(dp(20f))
        val centerX = p.x + w / 2f
        sideRight = centerX >= screenW / 2f
        p.x = edgeX(w)
        p.y = p.y.coerceIn(minY(), maxY(root.height.coerceAtLeast(dp(76f)), dp(36f)))
        moved = false
        safeUpdate()
        AppPrefs.get(this).edit()
            .putBoolean("edge_right", sideRight)
            .putFloat("edge_frac", p.y.toFloat() / screenH.coerceAtLeast(1))
            .apply()
    }

    private fun openMainApp() {
        try {
            startActivity(
                Intent(this, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            )
        } catch (_: Exception) {
        }
    }

    private fun toggleExpanded() {
        if (expanded) collapse() else expand()
    }

    private fun openPanel() {
        if (!expanded) expand()
    }

    private fun expand() {
        expanded = true
        moved = false
        cancelCollapse()
        handleView.visibility = View.GONE
        panelView.visibility = View.VISIBLE
        updateButtonStates()
        setWatchOutside(true)
        updateScreenMetrics()
        root.post {
            val p = lp ?: return@post
            updateScreenMetrics()
            val w = root.width.coerceAtLeast(1)
            val h = root.height.coerceAtLeast(1)
            p.x = edgeX(w)
            p.y = p.y.coerceIn(minY(), maxY(h, dp(36f)))
            safeUpdate()
        }
        if (mode == MODE_IDLE) scheduleCollapse(5000)
    }

    private fun collapse() {
        // Never collapse while recording, transcribing or translating.
        if (mode != MODE_IDLE) return
        cancelCollapse()
        expanded = false
        moved = false
        panelView.visibility = View.GONE
        handleView.visibility = View.VISIBLE
        cancelPulse()
        setWatchOutside(false)
        updateScreenMetrics()
        root.post {
            val p = lp ?: return@post
            updateScreenMetrics()
            val w = root.width.coerceAtLeast(1)
            val h = root.height.coerceAtLeast(dp(76f))
            p.x = edgeX(w)
            p.y = p.y.coerceIn(minY(), maxY(h, dp(12f)))
            safeUpdate()
        }
    }

    /** While expanded, get an ACTION_OUTSIDE for any tap that lands outside the panel. */
    private fun setWatchOutside(on: Boolean) {
        val p = lp ?: return
        val flag = WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH
        val has = (p.flags and flag) != 0
        if (has == on) return
        p.flags = if (on) (p.flags or flag) else (p.flags and flag.inv())
        safeUpdate()
    }

    private fun scheduleCollapse(delayMs: Long) {
        cancelCollapse()
        val r = Runnable {
            if (mode == MODE_IDLE && expanded) collapse()
        }
        collapsePending = r
        main.postDelayed(r, delayMs)
    }

    private fun cancelCollapse() {
        collapsePending?.let { main.removeCallbacks(it) }
        collapsePending = null
    }

    // -----------------------------------------------------------------------
    // Visual state
    // -----------------------------------------------------------------------

    private fun updateButtonStates() {
        val idleCircle = Color.parseColor("#1FFFFFFF")
        if (mode == MODE_REC_MIC) {
            btnMic.background = circleDrawable(Ui.AMBER)
            imgMic.imageTintList = ColorStateList.valueOf(Ui.BG)
        } else {
            btnMic.background = circleDrawable(idleCircle)
            imgMic.imageTintList = ColorStateList.valueOf(Ui.BONE)
            btnMic.alpha = 1f
        }
        if (mode == MODE_REC_TR) {
            btnTr.background = circleDrawable(Ui.AMBER)
            imgTr.imageTintList = ColorStateList.valueOf(Ui.BG)
        } else {
            btnTr.background = circleDrawable(idleCircle)
            imgTr.imageTintList = ColorStateList.valueOf(Ui.BONE)
            btnTr.alpha = 1f
        }
        val live = LiveSubtitleService.running
        imgCc.imageTintList = ColorStateList.valueOf(if (live) Ui.SKY else Ui.BONE)
        btnCc.background = circleDrawable(if (live) Color.parseColor("#267CC4FA") else idleCircle)
    }

    private fun startPulse() {
        cancelPulse()
        val anim = ValueAnimator.ofFloat(1f, 0.3f)
        anim.duration = 650
        anim.repeatCount = ValueAnimator.INFINITE
        anim.repeatMode = ValueAnimator.REVERSE
        anim.addUpdateListener { va ->
            val a = va.animatedValue as Float
            handleAccent.alpha = a
            if (mode == MODE_REC_MIC) btnMic.alpha = 0.55f + 0.45f * a
            if (mode == MODE_REC_TR) btnTr.alpha = 0.55f + 0.45f * a
        }
        anim.start()
        pulse = anim
    }

    private fun cancelPulse() {
        pulse?.cancel()
        pulse = null
        handleAccent.alpha = 1f
        btnMic.alpha = 1f
        btnTr.alpha = 1f
    }

    private fun styleStatus(text: String, persian: Boolean, gravity: Int) {
        statusText.visibility = View.VISIBLE
        statusText.alpha = 1f
        statusText.typeface = if (persian) Ui.vazir(this) else Typeface.DEFAULT
        statusText.textDirection = if (persian) View.TEXT_DIRECTION_RTL else View.TEXT_DIRECTION_LTR
        statusText.gravity = gravity
        statusText.text = text
    }

    private fun showBusy(text: String, spinner: Boolean) {
        statusSpinner.visibility = if (spinner) View.VISIBLE else View.GONE
        styleStatus(text, false, Gravity.LEFT or Gravity.CENTER_VERTICAL)
    }

    // -----------------------------------------------------------------------
    // Mic: dictation (1) and voice translation (2)
    // -----------------------------------------------------------------------

    private fun onMicOrTranslate(m: Int) {
        if (mode == MODE_BUSY) return
        if (mode == MODE_REC_MIC || mode == MODE_REC_TR) {
            // Tap again to stop recording early.
            recordStop = true
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            styleStatus("Microphone permission needed — open Nava", false, Gravity.LEFT or Gravity.CENTER_VERTICAL)
            statusSpinner.visibility = View.GONE
            scheduleCollapse(3200)
            return
        }
        cancelCollapse()
        mode = m
        recordStop = false
        updateButtonStates()
        startPulse()
        recStartedAt = SystemClock.uptimeMillis()
        main.removeCallbacks(recTimer)
        main.post(recTimer)
        showBusy("Listening… 0:00", spinner = false)
        recordThread = Thread({ recordLoop(m) }, "nava-edge-mic").also { it.start() }
    }

    private fun recordLoop(m: Int) {
        val sampleRate = RecordingConfig.SAMPLE_RATE
        val minBuf = AudioRecord.getMinBufferSize(sampleRate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val bufBytes = maxOf(minBuf, sampleRate / 5 * 2) * 2
        val rec = try {
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(sampleRate)
                .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                .build()
            AudioRecord.Builder()
                .setAudioSource(MediaRecorder.AudioSource.VOICE_RECOGNITION)
                .setAudioFormat(format)
                .setBufferSizeInBytes(bufBytes)
                .build()
        } catch (e: Exception) {
            null
        }
        if (rec == null || rec.state != AudioRecord.STATE_INITIALIZED) {
            try {
                rec?.release()
            } catch (_: Exception) {
            }
            main.post { finishWithError("Microphone unavailable", m) }
            return
        }

        // Growable float buffer (no boxing of ~1M samples during a long recording).
        var buf = FloatArray(sampleRate * 10)
        var len = 0
        val shortBuf = ShortArray(sampleRate / 10) // 100 ms
        val frameSamples = sampleRate * RecordingConfig.FRAME_MS / 1000 // 20 ms at 16 kHz
        val maxSamples = RecordingConfig.maxSamples(sampleRate)
        var speechMs = 0
        var silenceMs = 0L
        var totalMs = 0L
        var noise = 0.002f
        var spoke = false
        var readErrors = 0

        try {
            rec.startRecording()
            while (!recordStop && len < maxSamples) {
                val n = rec.read(shortBuf, 0, shortBuf.size)
                if (n == 0) {
                    // Transient empty read: keep waiting, never stop on it.
                    continue
                }
                if (n < 0) {
                    // A single negative code is not fatal either; only give up after repeats.
                    readErrors++
                    if (readErrors >= 25) break
                    try {
                        Thread.sleep(10)
                    } catch (_: InterruptedException) {
                        break
                    }
                    continue
                }
                readErrors = 0
                var i = 0
                while (i < n) {
                    val end = minOf(i + frameSamples, n) // 20 ms frames at 16 kHz
                    var sum = 0f
                    var count = 0
                    var k = i
                    while (k < end) {
                        val v = shortBuf[k] / 32768f
                        if (len == buf.size) buf = buf.copyOf(buf.size * 2)
                        buf[len++] = v
                        sum += v * v
                        count++
                        k++
                    }
                    val rms = sqrt(sum / count.coerceAtLeast(1))
                    val thr = RecordingConfig.silenceThreshold(noise)
                    val speech = rms > thr
                    if (speech) {
                        speechMs += RecordingConfig.FRAME_MS
                        silenceMs = 0
                        if (speechMs >= RecordingConfig.MIN_SPEECH_MS) spoke = true
                    } else {
                        silenceMs += RecordingConfig.FRAME_MS
                        noise = (noise * 0.97f + rms * 0.03f).coerceIn(0f, 0.02f)
                    }
                    totalMs += RecordingConfig.FRAME_MS
                    // Only an unfinished-thinking pause of several seconds ends a recording;
                    // tapping Mic/Tr again always stops it immediately.
                    if (spoke && silenceMs >= RecordingConfig.SILENCE_STOP_MS) recordStop = true
                    if (!spoke && totalMs >= RecordingConfig.INITIAL_SILENCE_MS) recordStop = true
                    i = end
                }
            }
        } catch (_: Throwable) {
            // fall through with whatever was recorded
        } finally {
            try {
                rec.stop()
            } catch (_: Throwable) {
            }
            try {
                rec.release()
            } catch (_: Throwable) {
            }
        }

        // True only when the generous safety cap ended the loop (not the user, not silence).
        val capReached = !recordStop && len >= maxSamples
        if (!spoke || len < 4000) {
            main.post { finishWithError("No speech detected", m) }
            return
        }
        val pcm = if (len == buf.size) buf else buf.copyOf(len)
        buf = FloatArray(0)
        main.post { onRecorded(pcm, m, capReached) }
    }

    private fun onRecorded(pcm: FloatArray, m: Int, capReached: Boolean) {
        main.removeCallbacks(recTimer)
        mode = MODE_BUSY
        cancelPulse()
        updateButtonStates()
        val busyLabel = when {
            capReached -> "10:00 limit — " + (if (m == MODE_REC_MIC) "transcribing…" else "translating…")
            m == MODE_REC_MIC -> "Transcribing…"
            else -> "Translating…"
        }
        showBusy(busyLabel, spinner = true)
        worker.execute {
            val modelsDir = ModelManager.modelsDir(this)
            if (!NativeBridge.asrReady()) {
                val err = try {
                    NativeBridge.initAsr(modelsDir.absolutePath)
                } catch (e: Throwable) {
                    e.message ?: "speech model init failed"
                }
                if (err.isNotEmpty()) {
                    main.post { finishWithError(humanize(err), m) }
                    return@execute
                }
            }

            val json = try {
                NativeBridge.transcribeAudio(pcm, true)
            } catch (e: Throwable) {
                null
            }
            if (json == null) {
                val err = try {
                    NativeBridge.lastError()
                } catch (e: Throwable) {
                    ""
                }
                main.post { finishWithError(humanize(err), m) }
                return@execute
            }
            val res = NativeBridge.parseSpeech(json)
            if (res == null || res.text.isBlank()) {
                main.post { finishWithError("No speech detected", m) }
                return@execute
            }

            var finalText = res.text.trim()
            var label = AppPrefs.langUpper(res.lang)
            if (m == MODE_REC_TR) {
                val target = AppPrefs.translateTo(this)
                if (target != res.lang) {
                    val translated = translateLocal(res.text, res.lang, target, false)
                    if (translated != null && translated.isNotBlank()) {
                        finalText = translated
                        label = AppPrefs.langUpper(res.lang) + "→" + AppPrefs.langUpper(target)
                    }
                }
            }
            HistoryStore.add(this, label, finalText)
            main.post { deliverResult(finalText, label) }
        }
    }

    private fun humanize(err: String): String {
        val e = err.trim()
        if (e.isEmpty()) return "Something went wrong"
        if (e.contains("missing", ignoreCase = true)) return "Models not downloaded — open Nava"
        return e
    }

    private fun translateLocal(text: String, src: String, dst: String, fastLive: Boolean): String? {
        if (src == dst) return text
        val init = try {
            NativeBridge.initTranslator(ModelManager.trDir(this).absolutePath)
        } catch (e: Throwable) {
            return null
        }
        if (init.isNotEmpty()) return null
        return try {
            NativeBridge.translateText(text, src, dst, fastLive)
        } catch (e: Throwable) {
            null
        }
    }

    private fun deliverResult(text: String, label: String) {
        main.removeCallbacks(recTimer)
        mode = MODE_IDLE
        cancelPulse()
        updateButtonStates()
        try {
            val cm = getSystemService(CLIPBOARD_SERVICE) as ClipboardManager
            cm.setPrimaryClip(ClipData.newPlainText("Nava", text))
        } catch (_: Exception) {
        }
        var pasted = false
        try {
            pasted = NavaAccessibilityService.instance?.pasteText(text) == true
        } catch (_: Exception) {
        }
        statusSpinner.visibility = View.GONE
        val preview = if (text.length > 44) text.substring(0, 44) + "…" else text
        val prefix = if (pasted) "Pasted ✓ " else "Copied ✓ "
        styleStatus(prefix + preview, Ui.hasPersian(text), if (Ui.hasPersian(text)) Gravity.RIGHT or Gravity.CENTER_VERTICAL else Gravity.LEFT or Gravity.CENTER_VERTICAL)
        scheduleCollapse(2600)
    }

    private fun finishWithError(msg: String, m: Int) {
        main.removeCallbacks(recTimer)
        mode = MODE_IDLE
        cancelPulse()
        updateButtonStates()
        statusSpinner.visibility = View.GONE
        styleStatus(msg, Ui.hasPersian(msg), if (Ui.hasPersian(msg)) Gravity.RIGHT or Gravity.CENTER_VERTICAL else Gravity.LEFT or Gravity.CENTER_VERTICAL)
        scheduleCollapse(3200)
    }

    // -----------------------------------------------------------------------
    // CC: toggle live subtitles over YouTube
    // -----------------------------------------------------------------------

    private fun toggleLive() {
        if (mode != MODE_IDLE) return
        if (LiveSubtitleService.running) {
            val stopIntent = Intent(this, LiveSubtitleService::class.java).setAction(LiveSubtitleService.ACTION_STOP)
            try {
                startService(stopIntent)
            } catch (_: Throwable) {
                try {
                    stopService(Intent(this, LiveSubtitleService::class.java))
                } catch (_: Throwable) {
                }
            }
            LiveSubtitleService.clearError()
            Toast.makeText(this, "Live subtitles off", Toast.LENGTH_SHORT).show()
            updateButtonStates()
            scheduleCollapse(1500)
            return
        }
        if (Build.VERSION.SDK_INT < 29) {
            Toast.makeText(this, "Live subtitles need Android 10 or newer", Toast.LENGTH_LONG).show()
            scheduleCollapse(2500)
            return
        }
        if (!ModelManager.coreReady(this)) {
            styleStatus("Download models in Nava first", false, Gravity.LEFT or Gravity.CENTER_VERTICAL)
            statusSpinner.visibility = View.GONE
            scheduleCollapse(3200)
            return
        }
        val overlayOk = try {
            Settings.canDrawOverlays(this)
        } catch (_: Throwable) {
            false
        }
        if (!overlayOk) {
            styleStatus("Allow Display over other apps", false, Gravity.LEFT or Gravity.CENTER_VERTICAL)
            statusSpinner.visibility = View.GONE
            scheduleCollapse(3200)
            return
        }
        LiveSubtitleService.clearError()
        try {
            collapse()
            startActivity(
                Intent(this, ProjectionConsentActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
        } catch (t: Throwable) {
            Toast.makeText(this, "Could not open screen-capture consent", Toast.LENGTH_SHORT).show()
        }
    }
}
