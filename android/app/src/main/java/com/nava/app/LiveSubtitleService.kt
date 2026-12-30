package com.nava.app

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.abs

/**
 * Live subtitles over YouTube (Android 10+).
 *
 *  - Uses MediaProjection consent (granted every session from ProjectionConsentActivity) plus
 *    AudioPlaybackCapture to capture internal playback audio (USAGE_MEDIA / USAGE_GAME / USAGE_UNKNOWN).
 *  - Android 14+ ordering rules honoured:
 *      1. startForeground(..., FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION) runs BEFORE
 *         getMediaProjection() (otherwise getMediaProjection throws SecurityException).
 *      2. MediaProjection.registerCallback() runs BEFORE AudioPlaybackCaptureConfiguration /
 *         AudioRecord is built.
 *  - The draggable dark subtitle bar is attached IMMEDIATELY when the service starts
 *    ("Listening for audio…" → "Listening…"), so it is always on screen even during silence.
 *  - Every platform/JNI step is wrapped in try/catch (Throwable): a failure shows a plain
 *    message (Toast + the bar / [lastError] for MainActivity) and stops the service instead
 *    of crashing the app process.
 *  - Resamples to 16 kHz mono float PCM, chunks with a low-latency energy VAD (~1.4 s max,
 *    ~280 ms silence flush, ~450 ms minimum speech). A dedicated single worker thread
 *    transcribes (tinyasr) and translates (tinytranslate, greedy beam=1 for speed) each chunk;
 *    at most 3 chunks wait in FIFO order (oldest drops first) so subtitles never lag far behind.
 *
 * Live subtitles are ALWAYS off on every app launch: the state is never persisted.
 */
class LiveSubtitleService : Service() {

    companion object {
        const val ACTION_START = "com.nava.app.action.LIVE_START"
        const val ACTION_STOP = "com.nava.app.action.LIVE_STOP"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
        private const val CHANNEL_ID = "nava_live"
        private const val NOTIF_ID = 102
        private const val MAX_PENDING = 3

        @Volatile
        var running = false
            private set

        /** Last human-readable failure, shown by MainActivity when live subtitles are off. */
        @Volatile
        var lastError: String? = null
            private set

        fun clearError() {
            lastError = null
        }

        fun reportError(message: String) {
            lastError = message
        }
    }

    private val main = Handler(Looper.getMainLooper())
    private lateinit var wm: WindowManager
    private var barRoot: LinearLayout? = null
    private var barText: TextView? = null
    private var barLp: WindowManager.LayoutParams? = null
    private var barWidth = 0
    @Volatile
    private var lastSubtitleAt = 0L

    private var projection: MediaProjection? = null
    private var projectionCallback: MediaProjection.Callback? = null
    @Volatile
    private var capturing = false
    private var captureThread: Thread? = null
    private var workerThread: Thread? = null
    @Volatile
    private var audioRecordRef: AudioRecord? = null

    private val queueLock = ReentrantLock()
    private val queueCond = queueLock.newCondition()
    private val pending = ArrayDeque<FloatArray>()
    @Volatile
    private var workerRun = false

    private var screenW = 0
    private var screenH = 0

    override fun onCreate() {
        super.onCreate()
        wm = getSystemService(WINDOW_SERVICE) as WindowManager
        updateMetrics()
        createChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    @Suppress("DEPRECATION")
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopLive()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                if (running) return START_NOT_STICKY
                if (Build.VERSION.SDK_INT < 29) {
                    fail("Live subtitles need Android 10 or newer")
                    return START_NOT_STICKY
                }
                val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, -1)
                val data: Intent? = try {
                    if (Build.VERSION.SDK_INT >= 33) {
                        intent.getParcelableExtra(EXTRA_RESULT_DATA, Intent::class.java)
                    } else {
                        intent.getParcelableExtra(EXTRA_RESULT_DATA)
                    }
                } catch (_: Throwable) {
                    null
                }
                if (data == null) {
                    fail("Screen capture consent was not received — try again")
                    return START_NOT_STICKY
                }

                // Android 14+: the mediaProjection foreground service MUST be running before
                // getMediaProjection() is called (otherwise SecurityException -> process crash).
                if (!startForegroundWithType()) {
                    fail(lastError ?: "Could not start the live subtitles service")
                    return START_NOT_STICKY
                }
                running = true
                lastError = null

                if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                    fail("Audio capture needs the Microphone permission")
                    return START_NOT_STICKY
                }
                if (!canDrawOverlays()) {
                    openOverlaySettings()
                    fail("Allow \"Display over other apps\" so the subtitle bar can show")
                    return START_NOT_STICKY
                }
                if (!ModelManager.coreReady(this)) {
                    fail("Speech models not downloaded — open Nava and download models")
                    return START_NOT_STICKY
                }

                // Show the bar right away, before any audio arrives, so the user always sees it.
                if (!showBar("Listening for audio…")) {
                    fail("Couldn't show the subtitle bar — allow \"Display over other apps\"")
                    return START_NOT_STICKY
                }
                startProjection(resultCode, data)
                return START_NOT_STICKY
            }
            else -> {
                stopSelf()
                return START_NOT_STICKY
            }
        }
    }

    override fun onDestroy() {
        try {
            if (running || projection != null || barRoot != null) stopLive()
        } catch (_: Throwable) {
        }
        super.onDestroy()
    }

    // -----------------------------------------------------------------------
    // Error handling
    // -----------------------------------------------------------------------

    private fun describe(t: Throwable): String {
        val m = t.message?.trim().orEmpty()
        return if (m.isEmpty()) t.javaClass.simpleName else m
    }

    private fun fail(message: String) {
        lastError = message
        try {
            Toast.makeText(this, message, Toast.LENGTH_LONG).show()
        } catch (_: Throwable) {
        }
        stopLive()
    }

    private fun canDrawOverlays(): Boolean = try {
        Settings.canDrawOverlays(this)
    } catch (_: Throwable) {
        false
    }

    private fun openOverlaySettings() {
        try {
            val i = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            startActivity(i)
        } catch (_: Throwable) {
        }
    }

    // -----------------------------------------------------------------------
    // Notification
    // -----------------------------------------------------------------------

    private fun createChannel() {
        try {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(CHANNEL_ID, "Live subtitles", NotificationManager.IMPORTANCE_LOW)
            ch.description = "Shown while Nava captures playback audio for live subtitles"
            ch.setShowBadge(false)
            nm.createNotificationChannel(ch)
        } catch (_: Throwable) {
        }
    }

    private fun buildNotification(): Notification {
        val open = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1,
            Intent(this, LiveSubtitleService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_nava)
            .setContentTitle("Nava live subtitles")
            .setContentText("Subtitle bar is on — tap × on the bar to stop")
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(R.drawable.ic_stat_nava, "Stop", stop)
            .build()
    }

    private fun startForegroundWithType(): Boolean {
        return try {
            val notif = buildNotification()
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
            } else {
                startForeground(NOTIF_ID, notif)
            }
            true
        } catch (t: Throwable) {
            lastError = "Foreground service refused: ${describe(t)}"
            false
        }
    }

    // -----------------------------------------------------------------------
    // Projection + capture
    // -----------------------------------------------------------------------

    private fun startProjection(resultCode: Int, data: Intent) {
        val proj: MediaProjection? = try {
            val mpm = getSystemService(MediaProjectionManager::class.java)
            mpm.getMediaProjection(resultCode, data)
        } catch (t: Throwable) {
            fail("Screen capture could not start: ${describe(t)}")
            return
        }
        if (proj == null) {
            fail("Screen capture consent failed — try again")
            return
        }
        projection = proj
        val cb = object : MediaProjection.Callback() {
            override fun onStop() {
                main.post {
                    if (running) fail("Screen sharing was stopped")
                }
            }
        }
        projectionCallback = cb
        try {
            // Android 14+: the callback must be registered before any capture is started.
            proj.registerCallback(cb, main)
        } catch (t: Throwable) {
            fail("Screen capture setup failed: ${describe(t)}")
            return
        }
        startAudioCapture(proj)
    }

    private fun startAudioCapture(proj: MediaProjection) {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            fail("Audio capture needs the Microphone permission")
            return
        }
        capturing = true
        workerRun = true
        try {
            workerThread = Thread({ workerLoop() }, "nava-live-worker").also { it.start() }
            captureThread = Thread({ captureLoop(proj) }, "nava-live-capture").also { it.start() }
        } catch (t: Throwable) {
            fail("Could not start audio capture: ${describe(t)}")
        }
    }

    private fun captureLoop(proj: MediaProjection) {
        try {
            if (Build.VERSION.SDK_INT < 29) return

            // Some capture sessions (e.g. Android 14 single-app sharing) cannot carry playback
            // audio. Keep the bar on screen with a clear message instead of crashing or hiding.
            val config: AudioPlaybackCaptureConfiguration = try {
                AudioPlaybackCaptureConfiguration.Builder(proj)
                    .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                    .addMatchingUsage(AudioAttributes.USAGE_GAME)
                    .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                    .build()
            } catch (t: Throwable) {
                val msg = "Audio isn't included in this capture — share Entire screen"
                main.post { onCaptureUnavailable(msg) }
                return
            }

            var rec: AudioRecord? = null
            var sampleRate = 48000
            val candidates = intArrayOf(48000, 44100, 16000)
            for (sr in candidates) {
                try {
                    val format = AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(sr)
                        .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                        .build()
                    val minBuf = AudioRecord.getMinBufferSize(sr, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
                    val bufBytes = maxOf(minBuf, sr / 5 * 2) * 2
                    val r = AudioRecord.Builder()
                        .setAudioFormat(format)
                        .setBufferSizeInBytes(bufBytes)
                        .setAudioPlaybackCaptureConfig(config)
                        .build()
                    if (r.state == AudioRecord.STATE_INITIALIZED) {
                        rec = r
                        sampleRate = sr
                        break
                    }
                    try {
                        r.release()
                    } catch (_: Throwable) {
                    }
                } catch (_: Throwable) {
                }
            }

            val audioRecord = rec
            if (audioRecord == null) {
                main.post { fail("Playback audio capture is not supported on this device") }
                return
            }
            audioRecordRef = audioRecord

            val resampler = Resampler(sampleRate, SpeechChunker.TARGET_RATE)
            val chunker = SpeechChunker()
            val shortBuf = ShortArray(2048)
            try {
                audioRecord.startRecording()
                if (audioRecord.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                    main.post { fail("Audio capture could not start") }
                    return
                }
                main.post { setPlaceholder("Listening…") }

                var readErrors = 0
                var zeroMs = 0
                var waitingShown = false
                while (capturing) {
                    val n = audioRecord.read(shortBuf, 0, shortBuf.size)
                    if (n == 0) continue
                    if (n < 0) {
                        readErrors++
                        if (readErrors >= 10) {
                            main.post { fail("Audio capture stopped (error $n)") }
                            break
                        }
                        try {
                            Thread.sleep(15)
                        } catch (_: InterruptedException) {
                            break
                        }
                        continue
                    }
                    readErrors = 0

                    var nonzero = false
                    val f = FloatArray(n)
                    for (i in 0 until n) {
                        val s = shortBuf[i]
                        if (s.toInt() != 0) nonzero = true
                        f[i] = s / 32768f
                    }
                    if (nonzero) {
                        zeroMs = 0
                        if (waitingShown) {
                            waitingShown = false
                            main.post { setPlaceholder("Listening…") }
                        }
                    } else {
                        zeroMs += n * 1000 / sampleRate
                        if (zeroMs >= 5000 && !waitingShown) {
                            waitingShown = true
                            main.post { setPlaceholder("Waiting for audio…") }
                        }
                    }

                    val pcm16k = resampler.push(f)
                    if (pcm16k.isEmpty()) continue
                    val chunks = chunker.push(pcm16k)
                    for (c in chunks) enqueueChunk(c)
                }
            } catch (t: Throwable) {
                if (capturing) main.post { fail("Audio capture stopped: ${describe(t)}") }
            } finally {
                try {
                    audioRecord.stop()
                } catch (_: Throwable) {
                }
                try {
                    audioRecord.release()
                } catch (_: Throwable) {
                }
                if (audioRecordRef === audioRecord) audioRecordRef = null
            }
        } catch (t: Throwable) {
            if (capturing) main.post { fail("Audio capture failed: ${describe(t)}") }
        }
    }

    /** The capture session cannot carry audio: keep the bar up with a clear message. */
    private fun onCaptureUnavailable(msg: String) {
        if (!running) return
        lastError = msg
        setPlaceholder(msg, force = true)
        workerRun = false
        try {
            queueLock.withLock {
                pending.clear()
                queueCond.signalAll()
            }
        } catch (_: Throwable) {
        }
        try {
            Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
        } catch (_: Throwable) {
        }
    }

    private fun enqueueChunk(pcm: FloatArray) {
        try {
            queueLock.withLock {
                if (!workerRun) return
                if (pending.size >= MAX_PENDING) pending.removeFirst()
                pending.addLast(pcm)
                queueCond.signalAll()
            }
        } catch (_: Throwable) {
        }
    }

    private fun workerLoop() {
        while (true) {
            var pcm: FloatArray? = null
            try {
                queueLock.withLock {
                    while (workerRun && pending.isEmpty()) {
                        try {
                            queueCond.await()
                        } catch (e: InterruptedException) {
                            return
                        }
                    }
                    if (!workerRun) return
                    pcm = pending.removeFirstOrNull()
                }
            } catch (_: Throwable) {
                return
            }
            val chunk = pcm ?: continue
            try {
                processChunk(chunk)
            } catch (_: Throwable) {
            }
        }
    }

    private fun processChunk(pcm: FloatArray) {
        if (!workerRun) return
        if (!NativeBridge.asrReady()) {
            val err = try {
                NativeBridge.initAsr(ModelManager.modelsDir(this).absolutePath)
            } catch (e: Throwable) {
                e.message ?: "speech init failed"
            }
            if (err.isNotEmpty()) {
                main.post { updateSubtitle("Speech models not downloaded — open Nava", "en") }
                return
            }
        }
        val json = try {
            NativeBridge.transcribeAudio(pcm, true)
        } catch (e: Throwable) {
            null
        } ?: return
        val res = NativeBridge.parseSpeech(json) ?: return
        val srcText = res.text.trim()
        if (srcText.isEmpty() || srcText.length < 2) return
        if (!workerRun) return

        val target = AppPrefs.translateTo(this)
        var shown = srcText
        var shownLang = res.lang
        if (target != res.lang) {
            val ready = try {
                NativeBridge.initTranslator(ModelManager.trDir(this).absolutePath).isEmpty()
            } catch (e: Throwable) {
                false
            }
            if (ready) {
                val tr = try {
                    NativeBridge.translateText(srcText, res.lang, target, true)
                } catch (e: Throwable) {
                    null
                }
                if (tr != null && tr.isNotBlank()) {
                    shown = tr.trim()
                    shownLang = target
                }
            }
        }
        try {
            HistoryStore.add(this, AppPrefs.langUpper(res.lang) + "→" + AppPrefs.langUpper(shownLang), shown)
        } catch (_: Throwable) {
        }
        main.post { updateSubtitle(shown, shownLang) }
    }

    // -----------------------------------------------------------------------
    // Subtitle bar overlay
    // -----------------------------------------------------------------------

    private fun dp(v: Float): Int = (v * resources.displayMetrics.density + 0.5f).toInt()

    private fun updateMetrics() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                val b = wm.currentWindowMetrics.bounds
                screenW = b.width()
                screenH = b.height()
            } else {
                val dm = resources.displayMetrics
                screenW = dm.widthPixels
                screenH = dm.heightPixels
            }
        } catch (_: Throwable) {
            val dm = resources.displayMetrics
            screenW = dm.widthPixels
            screenH = dm.heightPixels
        }
        if (screenW <= 0) screenW = 1080
        if (screenH <= 0) screenH = 1920
    }

    private fun showBar(initialText: String): Boolean {
        if (barRoot != null) {
            setPlaceholder(initialText, force = true)
            return true
        }
        if (!canDrawOverlays()) return false
        try {
            updateMetrics()

            val bar = LinearLayout(this)
            bar.orientation = LinearLayout.HORIZONTAL
            bar.gravity = Gravity.CENTER_VERTICAL
            bar.setPadding(dp(16f), dp(11f), dp(6f), dp(11f))
            bar.background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = dp(18f).toFloat()
                setColor(Color.parseColor("#F20B0C0E"))
                setStroke(dp(1f), Color.parseColor("#40E2C799"))
            }
            bar.elevation = dp(8f).toFloat()

            val tv = TextView(this)
            tv.setTextColor(Ui.BONE)
            tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            tv.maxLines = 3
            tv.setLineSpacing(0f, 1.12f)
            tv.setPadding(dp(2f), 0, dp(6f), 0)
            tv.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            tv.textDirection = View.TEXT_DIRECTION_LTR
            tv.gravity = Gravity.LEFT or Gravity.CENTER_VERTICAL
            tv.text = initialText
            bar.addView(
                tv,
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            )

            val close = TextView(this)
            close.text = "×"
            close.setTextColor(Ui.MUTED)
            close.setTextSize(TypedValue.COMPLEX_UNIT_SP, 24f)
            close.gravity = Gravity.CENTER
            close.contentDescription = "Stop live subtitles"
            close.setOnClickListener { stopLive() }
            bar.addView(close, LinearLayout.LayoutParams(dp(38f), dp(38f)))

            barWidth = (screenW * 0.92f).toInt().coerceAtMost(dp(620f)).coerceAtLeast(dp(200f))
            val params = WindowManager.LayoutParams(
                barWidth,
                WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
                PixelFormat.TRANSLUCENT
            )
            params.gravity = Gravity.TOP or Gravity.START
            val prefs = AppPrefs.get(this)
            val sx = prefs.getInt("sub_x", -1)
            val sy = prefs.getInt("sub_y", -1)
            params.x = if (sx >= 0) sx.coerceIn(0, (screenW - barWidth).coerceAtLeast(0)) else (screenW - barWidth) / 2
            params.y = if (sy >= 0) sy.coerceIn(dp(8f), (screenH - dp(80f)).coerceAtLeast(dp(8f))) else (screenH * 0.80f).toInt()

            bar.setOnTouchListener(object : View.OnTouchListener {
                private var downX = 0f
                private var downY = 0f
                private var startX = 0
                private var startY = 0
                private var dragging = false

                override fun onTouch(v: View, e: MotionEvent): Boolean {
                    val p = barLp ?: return false
                    when (e.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            downX = e.rawX
                            downY = e.rawY
                            startX = p.x
                            startY = p.y
                            dragging = false
                            return true
                        }
                        MotionEvent.ACTION_MOVE -> {
                            val dx = e.rawX - downX
                            val dy = e.rawY - downY
                            if (dragging || abs(dx) > dp(6f) || abs(dy) > dp(6f)) {
                                dragging = true
                                p.x = (startX + dx).toInt().coerceIn(0, (screenW - barWidth).coerceAtLeast(0))
                                p.y = (startY + dy).toInt().coerceIn(0, (screenH - dp(52f)).coerceAtLeast(0))
                                try {
                                    wm.updateViewLayout(v, p)
                                } catch (_: Throwable) {
                                }
                            }
                            return true
                        }
                        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                            if (dragging) {
                                try {
                                    AppPrefs.get(this@LiveSubtitleService).edit()
                                        .putInt("sub_x", p.x)
                                        .putInt("sub_y", p.y)
                                        .apply()
                                } catch (_: Throwable) {
                                }
                            }
                            return true
                        }
                        else -> return false
                    }
                }
            })

            try {
                wm.addView(bar, params)
            } catch (t: Throwable) {
                lastError = "Overlay failed: ${describe(t)}"
                return false
            }
            barRoot = bar
            barText = tv
            barLp = params
            return true
        } catch (t: Throwable) {
            lastError = "Overlay failed: ${describe(t)}"
            return false
        }
    }

    /** Status text ("Listening…", "Waiting for audio…") while no real subtitle is showing. */
    private fun setPlaceholder(text: String, force: Boolean = false) {
        val tv = barText ?: return
        try {
            if (!force && SystemClock.uptimeMillis() - lastSubtitleAt < 2500) return
            if (tv.text?.toString() == text) return
            tv.animate().cancel()
            tv.alpha = 1f
            tv.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            tv.textDirection = View.TEXT_DIRECTION_LTR
            tv.gravity = Gravity.LEFT or Gravity.CENTER_VERTICAL
            tv.text = text
            if (force) lastSubtitleAt = SystemClock.uptimeMillis()
        } catch (_: Throwable) {
        }
    }

    private fun updateSubtitle(text: String, lang: String) {
        val tv = barText ?: return
        try {
            lastSubtitleAt = SystemClock.uptimeMillis()
            val persian = lang == "fa" || Ui.hasPersian(text)
            if (persian) {
                tv.typeface = Ui.vazir(this)
                tv.textDirection = View.TEXT_DIRECTION_RTL
                tv.gravity = Gravity.RIGHT or Gravity.CENTER_VERTICAL
            } else {
                tv.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                tv.textDirection = View.TEXT_DIRECTION_LTR
                tv.gravity = Gravity.LEFT or Gravity.CENTER_VERTICAL
            }
            tv.animate().cancel()
            tv.alpha = 0f
            tv.text = text
            tv.animate().alpha(1f).setDuration(140).start()
        } catch (_: Throwable) {
        }
    }

    private fun hideBar() {
        val b = barRoot
        barRoot = null
        barText = null
        barLp = null
        if (b != null) {
            try {
                wm.removeView(b)
            } catch (_: Throwable) {
            }
        }
    }

    // -----------------------------------------------------------------------
    // Stop everything
    // -----------------------------------------------------------------------

    private fun stopLive() {
        capturing = false
        workerRun = false
        try {
            queueLock.withLock {
                pending.clear()
                queueCond.signalAll()
            }
        } catch (_: Throwable) {
        }
        try {
            audioRecordRef?.stop()
        } catch (_: Throwable) {
        }
        val proj = projection
        projection = null
        val cb = projectionCallback
        projectionCallback = null
        if (proj != null) {
            try {
                if (cb != null) proj.unregisterCallback(cb)
            } catch (_: Throwable) {
            }
            try {
                proj.stop()
            } catch (_: Throwable) {
            }
        }
        hideBar()
        running = false
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Throwable) {
        }
        try {
            stopSelf()
        } catch (_: Throwable) {
        }
    }
}
