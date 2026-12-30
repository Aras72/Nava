package com.nava.app

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

class MainActivity : Activity() {

    companion object {
        private const val REQ_MIC = 5001
        private const val REQ_NOTIF = 5002
    }

    private lateinit var txtVersion: TextView
    private lateinit var segFa: TextView
    private lateinit var segEn: TextView
    private lateinit var segTr: TextView
    private lateinit var txtEdgeState: TextView
    private lateinit var btnEdge: TextView
    private lateinit var txtLiveState: TextView
    private lateinit var btnLive: TextView
    private lateinit var txtModelSpeech: TextView
    private lateinit var txtModelTurkish: TextView
    private lateinit var txtModelTranslate: TextView
    private lateinit var progressModels: ProgressBar
    private lateinit var txtModelProgress: TextView
    private lateinit var btnDownload: TextView
    private lateinit var btnDownloadTr: TextView
    private lateinit var txtPermMic: TextView
    private lateinit var btnPermMic: TextView
    private lateinit var txtPermOverlay: TextView
    private lateinit var btnPermOverlay: TextView
    private lateinit var txtPermA11y: TextView
    private lateinit var btnPermA11y: TextView
    private lateinit var txtPermNotif: TextView
    private lateinit var btnPermNotif: TextView
    private lateinit var btnClearHistory: TextView
    private lateinit var historyList: LinearLayout
    private lateinit var txtHistoryEmpty: TextView
    private lateinit var rootScroll: ScrollView
    private lateinit var txtUpdateVersion: TextView
    private lateinit var btnUpdate: TextView
    private lateinit var txtUpdateStatus: TextView

    private val main = Handler(Looper.getMainLooper())
    @Volatile
    private var busyDownload = false

    // In-app updater state
    private var latestRelease: AndroidRelease? = null
    private var updateReadyFile: File? = null
    private var updateBusy = false
    private var updateAwaitingPermission = false

    private val tick = object : Runnable {
        override fun run() {
            refreshAll()
            main.postDelayed(this, 1500)
        }
    }

    private fun dp(v: Float): Int = (v * resources.displayMetrics.density + 0.5f).toInt()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        bindViews()
        applySystemBarInsets()

        val versionName = UpdateChecker.currentVersion(this)
        txtVersion.text = getString(R.string.header_subtitle, versionName)
        txtUpdateVersion.text = getString(R.string.footer_version, versionName)
        txtUpdateStatus.text = getString(R.string.update_status_idle)
        txtUpdateStatus.setTextColor(Ui.MUTED)

        segFa.setOnClickListener { setTranslateTo("fa") }
        segEn.setOnClickListener { setTranslateTo("en") }
        segTr.setOnClickListener { setTranslateTo("tr") }
        btnEdge.setOnClickListener { toggleEdge() }
        btnLive.setOnClickListener { toggleLive() }
        btnDownload.setOnClickListener { startDownload(includeTurkish = false) }
        btnDownloadTr.setOnClickListener { startDownload(includeTurkish = true) }
        btnPermMic.setOnClickListener { onMicPermissionClick() }
        btnPermOverlay.setOnClickListener { openOverlaySettings() }
        btnPermA11y.setOnClickListener { openAccessibilitySettings() }
        btnPermNotif.setOnClickListener { onNotificationPermissionClick() }
        btnClearHistory.setOnClickListener {
            HistoryStore.clear(this)
            refreshHistory()
            Toast.makeText(this, "History cleared", Toast.LENGTH_SHORT).show()
        }
        btnUpdate.setOnClickListener { onUpdateButtonClick() }

        // Warm up the native library off the main thread (never blocks startup).
        Thread({
            try {
                NativeBridge.nativeVersion()
            } catch (_: Throwable) {
            }
        }, "nava-warmup").start()

        refreshAll()
        refreshHistory()
    }

    private fun bindViews() {
        txtVersion = findViewById(R.id.txtVersion)
        segFa = findViewById(R.id.segFa)
        segEn = findViewById(R.id.segEn)
        segTr = findViewById(R.id.segTr)
        txtEdgeState = findViewById(R.id.txtEdgeState)
        btnEdge = findViewById(R.id.btnEdge)
        txtLiveState = findViewById(R.id.txtLiveState)
        btnLive = findViewById(R.id.btnLive)
        txtModelSpeech = findViewById(R.id.txtModelSpeech)
        txtModelTurkish = findViewById(R.id.txtModelTurkish)
        txtModelTranslate = findViewById(R.id.txtModelTranslate)
        progressModels = findViewById(R.id.progressModels)
        txtModelProgress = findViewById(R.id.txtModelProgress)
        btnDownload = findViewById(R.id.btnDownload)
        btnDownloadTr = findViewById(R.id.btnDownloadTr)
        txtPermMic = findViewById(R.id.txtPermMic)
        btnPermMic = findViewById(R.id.btnPermMic)
        txtPermOverlay = findViewById(R.id.txtPermOverlay)
        btnPermOverlay = findViewById(R.id.btnPermOverlay)
        txtPermA11y = findViewById(R.id.txtPermA11y)
        btnPermA11y = findViewById(R.id.btnPermA11y)
        txtPermNotif = findViewById(R.id.txtPermNotif)
        btnPermNotif = findViewById(R.id.btnPermNotif)
        btnClearHistory = findViewById(R.id.btnClearHistory)
        historyList = findViewById(R.id.historyList)
        txtHistoryEmpty = findViewById(R.id.txtHistoryEmpty)
        rootScroll = findViewById(R.id.rootScroll)
        txtUpdateVersion = findViewById(R.id.txtUpdateVersion)
        btnUpdate = findViewById(R.id.btnUpdate)
        txtUpdateStatus = findViewById(R.id.txtUpdateStatus)
    }

    // -----------------------------------------------------------------------
    // System-bar insets (Android 15 draws apps edge-to-edge by default)
    // -----------------------------------------------------------------------

    @Suppress("DEPRECATION")
    private fun applySystemBarInsets() {
        // On Android 15 (targetSdk 35) the window reaches under the status bar, the camera cutout
        // and the navigation / gesture bar. Draw edge-to-edge on every version we control and pad
        // the root scroll view by the exact system-bar + cutout insets, so the header never sits
        // under the status bar and the bottom buttons never sit under the gesture bar.
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.setSystemBarsAppearance(
                0,
                WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            )
        }
        rootScroll.setOnApplyWindowInsetsListener { v, insets ->
            val left: Int
            val top: Int
            val right: Int
            val bottom: Int
            if (Build.VERSION.SDK_INT >= 30) {
                val bars = insets.getInsets(
                    WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                )
                left = bars.left
                top = bars.top
                right = bars.right
                bottom = bars.bottom
            } else {
                @Suppress("DEPRECATION")
                left = insets.systemWindowInsetLeft
                @Suppress("DEPRECATION")
                top = insets.systemWindowInsetTop
                @Suppress("DEPRECATION")
                right = insets.systemWindowInsetRight
                @Suppress("DEPRECATION")
                bottom = insets.systemWindowInsetBottom
            }
            v.setPadding(left, top, right, bottom)
            insets
        }
        rootScroll.requestApplyInsets()
    }

    override fun onResume() {
        super.onResume()
        refreshAll()
        refreshHistory()
        main.removeCallbacks(tick)
        main.postDelayed(tick, 1500)
        // The user may have just allowed "Install unknown apps" for Nava — finish the update.
        if (updateAwaitingPermission && UpdateChecker.canInstallPackages(this)) {
            updateAwaitingPermission = false
            val apk = updateReadyFile
            if (apk != null && apk.exists()) startInstall(apk)
        }
    }

    override fun onPause() {
        super.onPause()
        main.removeCallbacks(tick)
    }

    override fun onDestroy() {
        super.onDestroy()
        main.removeCallbacks(tick)
    }

    // -----------------------------------------------------------------------
    // Refresh
    // -----------------------------------------------------------------------

    private fun refreshAll() {
        refreshSegments()
        refreshServices()
        refreshModels()
        refreshPermissions()
    }

    private fun refreshSegments() {
        val cur = AppPrefs.translateTo(this)
        styleSegment(segFa, cur == "fa")
        styleSegment(segEn, cur == "en")
        styleSegment(segTr, cur == "tr")
    }

    private fun styleSegment(v: TextView, selected: Boolean) {
        if (selected) {
            v.setBackgroundResource(R.drawable.bg_segment_selected)
            v.setTextColor(Ui.BG)
        } else {
            v.setBackgroundResource(R.drawable.bg_segment_idle)
            v.setTextColor(Ui.BONE)
        }
    }

    private fun setTranslateTo(lang: String) {
        AppPrefs.setTranslateTo(this, lang)
        refreshSegments()
    }

    private fun refreshServices() {
        val edgeOn = EdgeOverlayService.running
        txtEdgeState.text = getString(if (edgeOn) R.string.state_edge_running else R.string.state_off)
        txtEdgeState.setTextColor(if (edgeOn) Ui.SKY else Ui.MUTED)
        btnEdge.text = getString(if (edgeOn) R.string.stop_edge else R.string.start_edge)
        btnEdge.setBackgroundResource(if (edgeOn) R.drawable.btn_secondary else R.drawable.btn_primary)
        btnEdge.setTextColor(if (edgeOn) Ui.BONE else Ui.BG)

        val liveOn = LiveSubtitleService.running
        val liveErr = LiveSubtitleService.lastError
        if (Build.VERSION.SDK_INT < 29) {
            txtLiveState.text = getString(R.string.live_needs_10)
            txtLiveState.setTextColor(Ui.MUTED)
            btnLive.text = getString(R.string.live_needs_10)
            btnLive.setBackgroundResource(R.drawable.btn_secondary)
            btnLive.setTextColor(Ui.MUTED)
        } else {
            txtLiveState.text = when {
                liveOn -> getString(R.string.state_live_on)
                !liveErr.isNullOrBlank() -> liveErr
                else -> getString(R.string.state_live_off)
            }
            txtLiveState.setTextColor(if (liveOn) Ui.SKY else if (!liveErr.isNullOrBlank()) Ui.AMBER else Ui.MUTED)
            btnLive.text = getString(if (liveOn) R.string.stop_live else R.string.start_live)
            btnLive.setBackgroundResource(if (liveOn) R.drawable.btn_secondary else R.drawable.btn_primary)
            btnLive.setTextColor(if (liveOn) Ui.BONE else Ui.BG)
        }
    }

    private fun refreshModels() {
        val coreReady = ModelManager.coreReady(this)
        val turkishReady = ModelManager.turkishReady(this)
        val trReady = ModelManager.translatorReady(this)

        txtModelSpeech.text = getString(if (coreReady) R.string.model_speech_ready else R.string.model_speech_missing)
        txtModelSpeech.setTextColor(if (coreReady) Ui.SKY else Ui.MUTED)
        txtModelTurkish.text = getString(if (turkishReady) R.string.model_turkish_ready else R.string.model_turkish_missing)
        txtModelTurkish.setTextColor(if (turkishReady) Ui.SKY else Ui.MUTED)
        txtModelTranslate.text = getString(if (trReady) R.string.model_translate_ready else R.string.model_translate_missing)
        txtModelTranslate.setTextColor(if (trReady) Ui.SKY else Ui.MUTED)

        if (busyDownload) return

        if (coreReady && trReady) {
            progressModels.progress = 1000
            txtModelProgress.text = getString(R.string.model_progress_all_ready)
            btnDownload.text = getString(R.string.action_models_ready)
            btnDownload.alpha = 0.55f
            btnDownload.setBackgroundResource(R.drawable.btn_secondary)
            btnDownload.setTextColor(Ui.BONE)
        } else {
            progressModels.progress = 0
            txtModelProgress.text = getString(R.string.model_progress_idle)
            btnDownload.text = getString(R.string.download_models)
            btnDownload.alpha = 1f
            btnDownload.setBackgroundResource(R.drawable.btn_primary)
            btnDownload.setTextColor(Ui.BG)
        }
        if (turkishReady) {
            btnDownloadTr.text = getString(R.string.action_turkish_ready)
            btnDownloadTr.alpha = 0.55f
        } else {
            btnDownloadTr.text = getString(R.string.download_turkish)
            btnDownloadTr.alpha = 1f
        }
    }

    private fun refreshPermissions() {
        // Microphone
        val micOk = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        txtPermMic.text = getString(if (micOk) R.string.state_granted else R.string.state_not_granted)
        txtPermMic.setTextColor(if (micOk) Ui.SKY else Ui.MUTED)
        btnPermMic.text = getString(if (micOk) R.string.action_done_check else R.string.action_grant)
        btnPermMic.alpha = if (micOk) 0.55f else 1f

        // Display over other apps
        val overlayOk = try {
            Settings.canDrawOverlays(this)
        } catch (e: Exception) {
            false
        }
        txtPermOverlay.text = getString(if (overlayOk) R.string.state_allowed else R.string.state_not_allowed)
        txtPermOverlay.setTextColor(if (overlayOk) Ui.SKY else Ui.MUTED)
        btnPermOverlay.text = getString(if (overlayOk) R.string.action_done_check else R.string.action_open)
        btnPermOverlay.alpha = if (overlayOk) 0.55f else 1f

        // Accessibility (auto-paste)
        val a11yOk = isAccessibilityEnabled()
        txtPermA11y.text = getString(if (a11yOk) R.string.state_on_simple else R.string.state_off_simple)
        txtPermA11y.setTextColor(if (a11yOk) Ui.SKY else Ui.MUTED)
        btnPermA11y.text = getString(if (a11yOk) R.string.action_done_check else R.string.action_open)
        btnPermA11y.alpha = if (a11yOk) 0.55f else 1f

        // Notifications
        val notifOk = if (Build.VERSION.SDK_INT >= 33) {
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
        txtPermNotif.text = getString(if (notifOk) R.string.state_granted else R.string.state_not_granted)
        txtPermNotif.setTextColor(if (notifOk) Ui.SKY else Ui.MUTED)
        btnPermNotif.text = getString(if (notifOk) R.string.action_done_check else R.string.action_allow)
        btnPermNotif.alpha = if (notifOk) 0.55f else 1f
    }

    private fun isAccessibilityEnabled(): Boolean {
        if (NavaAccessibilityService.instance != null) return true
        return try {
            val enabled = Settings.Secure.getString(contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES) ?: return false
            val expected = "$packageName/${NavaAccessibilityService::class.java.name}"
            enabled.split(':').any { it.equals(expected, ignoreCase = true) }
        } catch (e: Exception) {
            false
        }
    }

    // -----------------------------------------------------------------------
    // Edge handle / live subtitles toggles
    // -----------------------------------------------------------------------

    private fun toggleEdge() {
        if (EdgeOverlayService.running) {
            try {
                startService(Intent(this, EdgeOverlayService::class.java).setAction(EdgeOverlayService.ACTION_STOP))
            } catch (_: Exception) {
            }
            main.postDelayed({ refreshAll() }, 400)
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Toast.makeText(this, "Allow Microphone first — dictation needs it", Toast.LENGTH_SHORT).show()
            requestMic()
            return
        }
        if (!Settings.canDrawOverlays(this)) {
            Toast.makeText(this, "Allow \"Display over other apps\", then tap again", Toast.LENGTH_LONG).show()
            openOverlaySettings()
            return
        }
        try {
            startForegroundService(Intent(this, EdgeOverlayService::class.java).setAction(EdgeOverlayService.ACTION_START))
        } catch (e: Exception) {
            Toast.makeText(this, "Could not start edge handle: ${e.message}", Toast.LENGTH_LONG).show()
        }
        main.postDelayed({ refreshAll() }, 500)
    }

    private fun toggleLive() {
        if (LiveSubtitleService.running) {
            try {
                startService(Intent(this, LiveSubtitleService::class.java).setAction(LiveSubtitleService.ACTION_STOP))
            } catch (_: Throwable) {
                try {
                    stopService(Intent(this, LiveSubtitleService::class.java))
                } catch (_: Throwable) {
                }
            }
            main.postDelayed({ refreshAll() }, 400)
            return
        }
        if (Build.VERSION.SDK_INT < 29) {
            Toast.makeText(this, "Live subtitles need Android 10 or newer", Toast.LENGTH_LONG).show()
            return
        }
        if (!ModelManager.coreReady(this)) {
            Toast.makeText(this, "Download the speech models first — live subtitles need them", Toast.LENGTH_LONG).show()
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Toast.makeText(this, "Allow Microphone first — audio capture needs it", Toast.LENGTH_SHORT).show()
            requestMic()
            return
        }
        if (!Settings.canDrawOverlays(this)) {
            Toast.makeText(this, "Allow \"Display over other apps\", then tap again", Toast.LENGTH_LONG).show()
            openOverlaySettings()
            return
        }
        LiveSubtitleService.clearError()
        try {
            startActivity(Intent(this, ProjectionConsentActivity::class.java))
        } catch (t: Throwable) {
            LiveSubtitleService.reportError("Could not open screen-capture consent")
            Toast.makeText(this, "Could not open screen-capture consent", Toast.LENGTH_LONG).show()
        }
    }

    // -----------------------------------------------------------------------
    // Model downloads
    // -----------------------------------------------------------------------

    private fun startDownload(includeTurkish: Boolean) {
        if (busyDownload) return
        if (includeTurkish) {
            if (ModelManager.turkishReady(this)) {
                Toast.makeText(this, "Turkish speech model is already downloaded", Toast.LENGTH_SHORT).show()
                return
            }
        } else {
            val missCore = ModelManager.missing(this, ModelManager.CORE_FILES)
            val missPacks = ModelManager.missing(this, ModelManager.TR_PACKS)
            if (missCore.isEmpty() && missPacks.isEmpty()) {
                Toast.makeText(this, "All models are already downloaded", Toast.LENGTH_SHORT).show()
                return
            }
        }
        busyDownload = true
        progressModels.progress = 0
        txtModelProgress.text = getString(R.string.model_progress_idle)

        Thread({
            var error: String? = null
            if (includeTurkish) {
                error = ModelManager.download(this, ModelManager.TR_SPEECH, true) { i, n, name, frac ->
                    main.post { setProgress("Turkish speech model", i, n, name, frac) }
                }
            } else {
                if (ModelManager.missing(this, ModelManager.CORE_FILES).isNotEmpty()) {
                    error = ModelManager.download(this, ModelManager.CORE_FILES, true) { i, n, name, frac ->
                        main.post { setProgress("Speech models", i, n, name, frac) }
                    }
                }
                if (error == null && ModelManager.missing(this, ModelManager.TR_PACKS).isNotEmpty()) {
                    error = ModelManager.download(this, ModelManager.TR_PACKS, false) { i, n, name, frac ->
                        main.post { setProgress("Translation packs", i, n, name, frac) }
                    }
                }
            }
            val err = error
            main.post {
                busyDownload = false
                if (err == null) {
                    progressModels.progress = 1000
                    txtModelProgress.text = getString(R.string.model_progress_done)
                    Toast.makeText(this, "Models downloaded — Nava works offline now", Toast.LENGTH_LONG).show()
                } else {
                    txtModelProgress.text = "Download failed: $err"
                    Toast.makeText(this, "Download failed: $err", Toast.LENGTH_LONG).show()
                }
                refreshModels()
                refreshAll()
            }
        }, "nava-download").start()
    }

    private fun setProgress(group: String, idx: Int, n: Int, name: String, frac: Float) {
        val overall = if (n <= 0) 0f else ((idx + frac) / n).coerceIn(0f, 1f)
        progressModels.progress = (overall * 1000).toInt()
        val pct = (frac * 100f).toInt().coerceIn(0, 100)
        txtModelProgress.text = "$group · $name · $pct%"
    }

    // -----------------------------------------------------------------------
    // Permissions
    // -----------------------------------------------------------------------

    private fun requestMic() {
        requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQ_MIC)
    }

    private fun onMicPermissionClick() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            Toast.makeText(this, "Microphone is already granted", Toast.LENGTH_SHORT).show()
            return
        }
        val asked = AppPrefs.get(this).getBoolean("mic_asked", false)
        if (asked && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
            openAppSettings()
        } else {
            requestMic()
        }
    }

    private fun onNotificationPermissionClick() {
        if (Build.VERSION.SDK_INT >= 33) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
                Toast.makeText(this, "Notifications are already granted", Toast.LENGTH_SHORT).show()
            } else {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIF)
            }
        } else {
            Toast.makeText(this, "Notifications are allowed on this Android version", Toast.LENGTH_SHORT).show()
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_MIC) {
            AppPrefs.get(this).edit().putBoolean("mic_asked", true).apply()
            val ok = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
            if (!ok) {
                Toast.makeText(this, "Microphone permission is needed for dictation and audio capture", Toast.LENGTH_LONG).show()
            }
            refreshAll()
        } else if (requestCode == REQ_NOTIF) {
            refreshAll()
        }
    }

    private fun openOverlaySettings() {
        try {
            val i = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName"))
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            startActivity(i)
        } catch (e: Exception) {
            openAppSettings()
        }
    }

    private fun openAccessibilitySettings() {
        try {
            startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
        } catch (e: Exception) {
            openAppSettings()
        }
    }

    private fun openAppSettings() {
        try {
            val i = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            startActivity(i)
        } catch (_: Exception) {
            Toast.makeText(this, "Open Android Settings → Apps → Nava", Toast.LENGTH_LONG).show()
        }
    }

    // -----------------------------------------------------------------------
    // In-app updates (GitHub Releases → download Nava.apk → install in place)
    // -----------------------------------------------------------------------

    private fun onUpdateButtonClick() {
        if (updateBusy) return
        val apk = updateReadyFile
        if (apk != null && apk.exists()) {
            startInstall(apk)
            return
        }
        val rel = latestRelease
        if (rel != null && UpdateChecker.compareVersions(rel.version, UpdateChecker.currentVersion(this)) > 0) {
            startUpdateDownload(rel)
            return
        }
        checkForUpdates()
    }

    private fun setUpdateStatus(text: String, color: Int) {
        txtUpdateStatus.text = text
        txtUpdateStatus.setTextColor(color)
    }

    private fun checkForUpdates() {
        if (updateBusy) return
        updateBusy = true
        btnUpdate.isEnabled = false
        btnUpdate.alpha = 0.6f
        btnUpdate.text = getString(R.string.update_checking)
        setUpdateStatus(getString(R.string.update_checking_status), Ui.MUTED)
        Thread({
            var release: AndroidRelease? = null
            var error: String? = null
            try {
                release = UpdateChecker.fetchLatestAndroidRelease()
            } catch (t: Throwable) {
                error = t.message ?: t.javaClass.simpleName
            }
            val rel = release
            val err = error
            main.post {
                updateBusy = false
                if (isFinishing || isDestroyed) return@post
                applyUpdateCheckResult(rel, err)
            }
        }, "nava-update-check").start()
    }

    private fun applyUpdateCheckResult(release: AndroidRelease?, error: String?) {
        val current = UpdateChecker.currentVersion(this)
        btnUpdate.isEnabled = true
        btnUpdate.alpha = 1f
        if (error != null || release == null) {
            latestRelease = null
            btnUpdate.text = getString(R.string.update_check)
            setUpdateStatus(
                if (error != null) getString(R.string.update_check_failed, error)
                else getString(R.string.update_no_release),
                Ui.AMBER
            )
            return
        }
        if (UpdateChecker.compareVersions(release.version, current) > 0) {
            latestRelease = release
            btnUpdate.text = getString(R.string.update_download_install)
            setUpdateStatus(
                getString(R.string.update_available, release.version) + " " + UpdateChecker.signatureHint(this),
                Ui.SKY
            )
        } else {
            latestRelease = null
            btnUpdate.text = getString(R.string.update_check)
            setUpdateStatus(getString(R.string.update_latest, current), Ui.SKY)
        }
    }

    private fun startUpdateDownload(release: AndroidRelease) {
        if (updateBusy) return
        updateBusy = true
        btnUpdate.isEnabled = false
        btnUpdate.alpha = 0.6f
        btnUpdate.text = getString(R.string.update_downloading_button)
        setUpdateStatus(getString(R.string.update_downloading, 0), Ui.MUTED)
        Thread({
            var file: File? = null
            var error: String? = null
            try {
                file = UpdateChecker.downloadApk(this, release) { pct ->
                    main.post {
                        if (!isFinishing && !isDestroyed) {
                            setUpdateStatus(getString(R.string.update_downloading, pct), Ui.MUTED)
                        }
                    }
                }
            } catch (t: Throwable) {
                error = t.message ?: t.javaClass.simpleName
            }
            val f = file
            val err = error
            main.post {
                updateBusy = false
                if (isFinishing || isDestroyed) return@post
                btnUpdate.isEnabled = true
                btnUpdate.alpha = 1f
                if (f != null && f.exists()) {
                    updateReadyFile = f
                    btnUpdate.text = getString(R.string.update_install)
                    setUpdateStatus(getString(R.string.update_downloaded), Ui.SKY)
                    startInstall(f)
                } else {
                    btnUpdate.text = getString(R.string.update_download_install)
                    setUpdateStatus(getString(R.string.update_download_failed, err ?: "unknown error"), Ui.AMBER)
                }
            }
        }, "nava-update-download").start()
    }

    private fun startInstall(apk: File) {
        if (!UpdateChecker.canInstallPackages(this)) {
            updateAwaitingPermission = true
            val opened = UpdateChecker.openInstallPermissionSettings(this)
            if (opened) {
                setUpdateStatus(getString(R.string.update_allow_installs), Ui.AMBER)
                Toast.makeText(this, "Allow Nava to install updates, then come back", Toast.LENGTH_LONG).show()
            } else {
                fallbackToReleasePage()
            }
            return
        }
        updateAwaitingPermission = false
        if (UpdateChecker.launchInstaller(this, apk)) {
            setUpdateStatus(getString(R.string.update_installer_opened), Ui.SKY)
            return
        }
        // The package installer could not be opened directly — let the browser handle it.
        fallbackToReleasePage()
    }

    private fun fallbackToReleasePage() {
        val rel = latestRelease
        if (rel != null && UpdateChecker.openReleasePage(this, rel.pageUrl)) {
            setUpdateStatus(getString(R.string.update_open_release_fallback), Ui.AMBER)
        } else {
            setUpdateStatus(getString(R.string.update_install_failed), Ui.AMBER)
        }
    }

    // -----------------------------------------------------------------------
    // History
    // -----------------------------------------------------------------------

    private fun refreshHistory() {
        historyList.removeAllViews()
        val items = HistoryStore.list(this)
        if (items.isEmpty()) {
            txtHistoryEmpty.visibility = View.VISIBLE
            return
        }
        txtHistoryEmpty.visibility = View.GONE
        val fmt = SimpleDateFormat("MMM d · HH:mm", Locale.US)
        val max = minOf(items.size, 40)
        for (i in 0 until max) {
            val item = items[i]
            val persian = Ui.hasPersian(item.text)

            val tv = TextView(this)
            tv.typeface = if (persian) Ui.vazir(this) else Typeface.DEFAULT
            tv.setTextColor(Ui.BONE)
            tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            tv.text = item.text
            tv.maxLines = 4
            tv.ellipsize = TextUtils.TruncateAt.END
            tv.setLineSpacing(0f, 1.15f)
            if (persian) {
                tv.textDirection = View.TEXT_DIRECTION_RTL
                tv.gravity = Gravity.RIGHT
            } else {
                tv.textDirection = View.TEXT_DIRECTION_LTR
                tv.gravity = Gravity.LEFT
            }

            val meta = TextView(this)
            val label = if (item.label.isBlank()) "" else item.label + " · "
            meta.text = label + fmt.format(Date(item.time)) + " · " + getString(R.string.history_tap_hint)
            meta.setTextColor(Ui.MUTED)
            meta.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)

            val row = LinearLayout(this)
            row.orientation = LinearLayout.VERTICAL
            row.setBackgroundResource(R.drawable.bg_history_item)
            row.setPadding(dp(12f), dp(10f), dp(12f), dp(9f))
            row.addView(tv)
            row.addView(meta)
            val lp = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT)
            lp.topMargin = dp(8f)
            row.layoutParams = lp
            row.setOnClickListener {
                try {
                    val cm = getSystemService(CLIPBOARD_SERVICE) as ClipboardManager
                    cm.setPrimaryClip(ClipData.newPlainText("Nava", item.text))
                    Toast.makeText(this@MainActivity, "Copied", Toast.LENGTH_SHORT).show()
                } catch (_: Exception) {
                }
            }
            historyList.addView(row)
        }
    }
}
