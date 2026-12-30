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
import android.content.res.ColorStateList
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
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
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
 *  - Resamples to 16 kHz mono float PCM, chunks with a low-latency energy VAD (~1.4 s max,
 *    ~280 ms silence flush, ~450 ms minimum speech).
 *  - A dedicated single worker thread transcribes (tinyasr) and translates (tinytranslate,
 *    greedy beam=1 for speed) each chunk; at most 3 chunks wait in FIFO order (oldest drops
 *    first) so the subtitles never fall hopelessly behind.
 *  - Draws a draggable dark floating subtitle bar with embedded Vazirmatn (RTL for Persian,
 *    LTR for English/Turkish). Its × button stops capture, releases the projection and hides the bar.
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
    }

    private val main = Handler(Looper.getMainLooper())
    private lateinit var wm: WindowManager
    private var barRoot: LinearLayout? = null
    private var barText: TextView? = null
    private var barLp: WindowManager.LayoutParams? = null
    private var barWidth = 0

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
                    Toast.makeText(this, "Live subtitles need Android 10 or newer", Toast.LENGTH_LONG).show()
                    stopSelf()
                    return START_NOT_STICKY
                }
                val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, -1)
                val data: Intent? = if (Build.VERSION.SDK_INT >= 33) {
                    intent.getParcelableExtra(EXTRA_RESULT_DATA, Intent::class.java)
                } else {
                    intent.getParcelableExtra(EXTRA_RESULT_DATA)
                }
                if (resultCode == -1 || data == null) {
                    stopSelf()
                    return START_NOT_STICKY
                }
                if (!startForegroundWithType()) {
                    stopSelf()
                    return START_NOT_STICKY
                }
                running = true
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
        if (running || projection != null || barRoot != null) stopLive()
        super.onDestroy()
    }

    // -----------------------------------------------------------------------
    // Notification
    // -----------------------------------------------------------------------

    private fun createChannel() {
        val nm = getSystemService(NotificationManager::class.java)
        val ch = NotificationChannel(CHANNEL_ID, "Live subtitles", NotificationManager.IMPORTANCE_LOW)
        ch.description = "Shown while Nava captures playback audio for live subtitles"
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
        val notif = buildNotification()
        return try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
            } else {
                startForeground(NOTIF_ID, notif)
            }
            true
        } catch (e: Exception) {
            Toast.makeText(this, "Could not start live subtitles: ${e.message}", Toast.LENGTH_LONG).show()
            false
        }
    }

    // -----------------------------------------------------------------------
    // Projection + capture
    // -----------------------------------------------------------------------

    private fun startProjection(resultCode: Int, data: Intent) {
        val mpm = getSystemService(MediaProjectionManager::class.java)
        val proj = try {
            mpm.getMediaProjection(resultCode, data)
        } catch (e: Exception) {
            null
        }
        if (proj == null) {
            Toast.makeText(this, "Screen capture consent failed", Toast.LENGTH_SHORT).show()
            stopLive()
            return
        }
        projection = proj
        val cb = object : MediaProjection.Callback() {
            override fun onStop() {
                main.post { stopLive() }
            }
        }
        projectionCallback = cb
        try {
            proj.registerCallback(cb, main)
        } catch (_: Exception) {
        }
        showBar()
        startAudioCapture(proj)
    }

    private fun startAudioCapture(proj: MediaProjection) {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Toast.makeText(this, "Audio capture needs the Microphone permission", Toast.LENGTH_LONG).show()
            stopLive()
            return
        }
        capturing = true
        workerRun = true
        workerThread = Thread({ workerLoop() }, "nava-live-worker").also { it.start() }
        captureThread = Thread({ captureLoop(proj) }, "nava-live-capture").also { it.start() }
    }

    private fun captureLoop(proj: MediaProjection) {
        if (Build.VERSION.SDK_INT < 29) return
        val config = AudioPlaybackCaptureConfiguration.Builder(proj)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
            .build()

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
                } catch (_: Exception) {
                }
            } catch (_: Exception) {
            }
        }

        val audioRecord = rec
        if (audioRecord == null) {
            main.post { onCaptureFailed("Playback audio capture is not supported on this device") }
            return
        }
        audioRecordRef = audioRecord

        val resampler = Resampler(sampleRate, SpeechChunker.TARGET_RATE)
        val chunker = SpeechChunker()
        val shortBuf = ShortArray(2048)
        try {
            audioRecord.startRecording()
            while (capturing) {
                val n = audioRecord.read(shortBuf, 0, shortBuf.size)
                if (n <= 0) {
                    if (n < 0) break
                    continue
                }
                val f = FloatArray(n)
                for (i in 0 until n) f[i] = shortBuf[i] / 32768f
                val pcm16k = resampler.push(f)
                if (pcm16k.isEmpty()) continue
                val chunks = chunker.push(pcm16k)
                for (c in chunks) enqueueChunk(c)
            }
        } catch (e: Exception) {
            if (capturing) main.post { onCaptureFailed("Audio capture stopped: ${e.message}") }
        } finally {
            try {
                audioRecord.stop()
            } catch (_: Exception) {
            }
            try {
                audioRecord.release()
            } catch (_: Exception) {
            }
            if (audioRecordRef === audioRecord) audioRecordRef = null
        }
    }

    private fun onCaptureFailed(msg: String) {
        if (!running) return
        Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
        stopLive()
    }

    private fun enqueueChunk(pcm: FloatArray) {
        queueLock.withLock {
            if (!workerRun) return
            if (pending.size >= MAX_PENDING) pending.removeFirst()
            pending.addLast(pcm)
            queueCond.signalAll()
        }
    }

    private fun workerLoop() {
        while (true) {
            var pcm: FloatArray? = null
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
        HistoryStore.add(this, AppPrefs.langUpper(res.lang) + "→" + AppPrefs.langUpper(shownLang), shown)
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
        } catch (_: Exception) {
            val dm = resources.displayMetrics
            screenW = dm.widthPixels
            screenH = dm.heightPixels
        }
        if (screenW <= 0) screenW = 1080
        if (screenH <= 0) screenH = 1920
    }

    private fun showBar() {
        if (barRoot != null) return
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
        tv.text = "Listening…"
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
                            } catch (_: Exception) {
                            }
                        }
                        return true
                    }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        if (dragging) {
                            AppPrefs.get(this@LiveSubtitleService).edit()
                                .putInt("sub_x", p.x)
                                .putInt("sub_y", p.y)
                                .apply()
                        }
                        return true
                    }
                    else -> return false
                }
            }
        })

        try {
            wm.addView(bar, params)
            barRoot = bar
            barText = tv
            barLp = params
        } catch (e: Exception) {
            Toast.makeText(this, "Overlay permission is needed for the subtitle bar", Toast.LENGTH_LONG).show()
            stopLive()
        }
    }

    private fun updateSubtitle(text: String, lang: String) {
        val tv = barText ?: return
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
    }

    private fun hideBar() {
        val b = barRoot
        barRoot = null
        barText = null
        barLp = null
        if (b != null) {
            try {
                wm.removeView(b)
            } catch (_: Exception) {
            }
        }
    }

    // -----------------------------------------------------------------------
    // Stop everything
    // -----------------------------------------------------------------------

    private fun stopLive() {
        capturing = false
        workerRun = false
        queueLock.withLock {
            pending.clear()
            queueCond.signalAll()
        }
        try {
            audioRecordRef?.stop()
        } catch (_: Exception) {
        }
        val proj = projection
        projection = null
        val cb = projectionCallback
        projectionCallback = null
        if (proj != null) {
            try {
                if (cb != null) proj.unregisterCallback(cb)
            } catch (_: Exception) {
            }
            try {
                proj.stop()
            } catch (_: Exception) {
            }
        }
        hideBar()
        running = false
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Exception) {
        }
        stopSelf()
    }
}
