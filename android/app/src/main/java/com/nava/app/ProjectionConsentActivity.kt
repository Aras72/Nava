package com.nava.app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.widget.Toast

/**
 * Invisible trampoline that shows Android's standard MediaProjection consent dialog and,
 * on approval, starts LiveSubtitleService with the one-time consent token. Launched from
 * the MainActivity button or from the edge handle's CC button.
 */
class ProjectionConsentActivity : Activity() {

    companion object {
        private const val REQ_CONSENT = 4201
    }

    private var launched = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT < 29) {
            Toast.makeText(this, "Live subtitles need Android 10 or newer", Toast.LENGTH_LONG).show()
            finish()
            return
        }
        if (savedInstanceState == null) requestConsent()
    }

    private fun requestConsent() {
        if (launched) return
        launched = true
        val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(mpm.createScreenCaptureIntent(), REQ_CONSENT)
        } catch (e: Exception) {
            Toast.makeText(this, "Screen capture is unavailable on this device", Toast.LENGTH_SHORT).show()
            finish()
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_CONSENT) return
        if (resultCode == RESULT_OK && data != null) {
            val svc = Intent(this, LiveSubtitleService::class.java)
                .setAction(LiveSubtitleService.ACTION_START)
                .putExtra(LiveSubtitleService.EXTRA_RESULT_CODE, resultCode)
                .putExtra(LiveSubtitleService.EXTRA_RESULT_DATA, data)
            try {
                startForegroundService(svc)
            } catch (e: Exception) {
                Toast.makeText(this, "Could not start live subtitles", Toast.LENGTH_SHORT).show()
            }
        } else {
            Toast.makeText(this, "Screen capture permission is needed for live subtitles", Toast.LENGTH_SHORT).show()
        }
        finish()
    }
}
