package com.nava.app

import android.annotation.TargetApi
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Toast

/**
 * Invisible trampoline that shows Android's standard MediaProjection consent dialog and,
 * on approval, starts LiveSubtitleService with the one-time consent token. Launched from
 * the MainActivity button or from the edge handle's CC button.
 *
 * On Android 14+ the consent intent asks for the default display only
 * (MediaProjectionConfig.createConfigForDefaultDisplay()): the single-app chooser brings the
 * chosen app to the front and cannot reliably carry playback audio, which made the
 * foreground-service launch fail (nothing happened after picking an app).
 *
 * The service is only started once this activity is actually resumed again (after the system
 * dialog closes), and the activity stays for a moment afterwards so the service can enter the
 * foreground without hitting Android's background-start restrictions.
 */
class ProjectionConsentActivity : Activity() {

    companion object {
        private const val REQ_CONSENT = 4201
    }

    private var launched = false
    private var resumed = false
    private var handled = false
    private var started = false
    private var pendingCode = 0
    private var pendingData: Intent? = null
    private val main = Handler(Looper.getMainLooper())

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT < 29) {
            toast("Live subtitles need Android 10 or newer")
            safeFinish()
            return
        }
        if (savedInstanceState == null) {
            requestConsent()
        } else {
            // Recreated while the dialog was up: the pending result still arrives through
            // onActivityResult; never leave this invisible activity lingering forever.
            main.postDelayed({ if (!started) safeFinish() }, 4000L)
        }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        maybeStartService()
    }

    override fun onPause() {
        resumed = false
        super.onPause()
    }

    private fun requestConsent() {
        if (launched) return
        launched = true
        val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(createConsentIntent(mpm), REQ_CONSENT)
        } catch (t: Throwable) {
            toast("Screen capture is unavailable on this device")
            safeFinish()
        }
    }

    private fun createConsentIntent(mpm: MediaProjectionManager): Intent {
        return if (Build.VERSION.SDK_INT >= 34) {
            createDisplayOnlyIntent(mpm)
        } else {
            mpm.createScreenCaptureIntent()
        }
    }

    @TargetApi(34)
    private fun createDisplayOnlyIntent(mpm: MediaProjectionManager): Intent {
        return mpm.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_CONSENT) return
        handled = true
        if (resultCode == RESULT_OK && data != null) {
            pendingCode = resultCode
            pendingData = data
            maybeStartService()
        } else {
            toast("Screen capture permission is needed for live subtitles")
            safeFinish()
        }
    }

    private fun maybeStartService() {
        if (started || !handled || !resumed) return
        val data = pendingData ?: return
        started = true
        // Post so the service starts once this activity is fully resumed and on top.
        main.post { startLiveService(pendingCode, data) }
    }

    private fun startLiveService(code: Int, data: Intent) {
        val svc = Intent(this, LiveSubtitleService::class.java)
            .setAction(LiveSubtitleService.ACTION_START)
            .putExtra(LiveSubtitleService.EXTRA_RESULT_CODE, code)
            .putExtra(LiveSubtitleService.EXTRA_RESULT_DATA, data)
        try {
            startForegroundService(svc)
            // Stay in the foreground for a moment while the service calls startForeground().
            main.postDelayed({ safeFinish() }, 300L)
        } catch (t: Throwable) {
            val raw = t.message?.trim().orEmpty().ifEmpty { t.javaClass.simpleName }
            val short = if (raw.length > 60) raw.take(60) + "…" else raw
            val msg = "Could not start live subtitles: $short"
            LiveSubtitleService.reportError(msg)
            toast(msg)
            safeFinish()
        }
    }

    private fun toast(msg: String) {
        try {
            Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
        } catch (_: Throwable) {
        }
    }

    private fun safeFinish() {
        try {
            if (!isFinishing) finish()
        } catch (_: Throwable) {
        }
    }

    override fun onDestroy() {
        try {
            main.removeCallbacksAndMessages(null)
        } catch (_: Throwable) {
        }
        super.onDestroy()
    }
}
