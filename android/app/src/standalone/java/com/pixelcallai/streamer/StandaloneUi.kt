// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.NotificationManager
import android.app.role.RoleManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.database.ContentObserver
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import android.provider.CalendarContract
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Base64
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.View
import android.webkit.DownloadListener
import android.webkit.JavascriptInterface
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.ImageView
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.pixelcallai.streamer.live.LiveJsBridge
import com.pixelcallai.streamer.live.NotifyEvent
import com.pixelcallai.streamer.live.NotifyPolicy
import com.pixelcallai.streamer.live.NotifySettingsStore
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Pure mobile App host for Android Standalone edition:
 * - Full-screen WebView showing `/calls/mobile` (`standalone.html`) with zero desktop/hybrid chrome.
 *   The console never goes over the network: the page lives at [CONSOLE_ORIGIN], a reserved
 *   address that never resolves, and every request for it is answered by the agent inside this
 *   app ([EmbeddedAgent.http]): GET and HEAD in [WebViewClient.shouldInterceptRequest], requests
 *   with a body through [MobileAppJsBridge.httpRequest] (a web view cannot pass a body on).
 * - Direct `@JavascriptInterface` (`window.BageoAndroid`) bridging single-phone AI mode switching,
 *   Google Phone / native dialpad launch, permission & role setup, native contacts sync,
 *   local mobile preferences, haptics, file picker/export, and dynamic system bars.
 */
class StandaloneUi(private val activity: Activity) {
    private lateinit var rootView: View
    private lateinit var webView: WebView
    private lateinit var loadingOverlay: View

    private val handler = Handler(Looper.getMainLooper())
    private var pendingOpenCallId: String? = null
    /** The tab a tapped notice asked for (`open_tab`), switched to once the page is ready. */
    private var pendingOpenTab: String? = null
    /** What that notice is about, on that tab (`open_item`). */
    private var pendingOpenItem: String = ""
    /** The question a tapped errand notice is about (`open_question`). */
    private var pendingOpenQuestion: String = ""
    private var pendingAutoAiAfterPerms = false
    private var pendingStarredToWhitelist = true
    private var embeddedSettingsSynced = false
    private var consoleLoaded = false
    private var pageReady = false

    /** The system bars as last reported; the page gets them as --bageo-inset-* (see [injectInsets]). */
    private var lastBars: androidx.core.graphics.Insets? = null
    private var lastImeUp = false
    private val themeBridge by lazy { ThemeBridge(activity) }
    private var grantRequestedAt = 0L
    private var grantRationaleBefore: Map<String, Boolean> = emptyMap()
    private var contactsRationaleBefore = false
    private var contactsRequestedAt = 0L
    private var calendarRationaleBefore: Map<String, Boolean> = emptyMap()
    private var calendarRequestedAt = 0L
    /** The page is showing something from the calendar and wants to hear of changes. */
    private var calendarWatched = false
    private var calendarObserver: ContentObserver? = null
    /** A burst of changes (a sync) reaches the page once. */
    private val calendarChanged = Runnable {
        if (consoleLoaded && ::webView.isInitialized && !activity.isDestroyed) {
            webView.evaluateJavascript("if(window.__onBageoCalendarChanged)window.__onBageoCalendarChanged();", null)
        }
    }
    private var backCallback: Any? = null
    private var lastStartAttempt = 0L

    /** Runs the page's console requests off the main thread. */
    private val httpExecutor: ExecutorService = Executors.newCachedThreadPool()

    private var fileUploadCallback: ValueCallback<Array<Uri>>? = null
    private var pendingExport: PendingExport? = null
    private var liveBridge: LiveJsBridge? = null

    /** Headers (the console password) for the backup file being picked; null: none asked. */
    private var pendingImportHeaders: String? = null

    /** Byte cap the page gave for the text file being picked; null: none asked. */
    private var pendingFaqMax: Int? = null

    private data class PendingExport(
        val stagedFile: File?,
        /** Console path to fetch from the agent (instead of [stagedFile]). */
        val downloadTarget: String?,
        val filename: String,
        val mimeType: String,
    )

    private val modeListener = PhoneModeManager.Listener {
        activity.runOnUiThread {
            if (!activity.isDestroyed) pushNativeState()
        }
    }

    /** Every switch's end, also a retry or one from the tile: the page shows how it went. */
    private val resultListener = PhoneModeManager.ResultListener {
        activity.runOnUiThread {
            if (!activity.isDestroyed) pushNativeState()
        }
    }

    private val holdListener = Runnable {
        activity.runOnUiThread {
            if (!activity.isDestroyed) pushNativeState()
        }
    }

    private val pollRunnable = object : Runnable {
        override fun run() {
            if (activity.isDestroyed) return
            checkEmbeddedReady()
            pushNativeState()
            handler.postDelayed(this, if (consoleLoaded) TICK_MS else POLL_READY_MS)
        }
    }

    private val backPollRunnable = object : Runnable {
        override fun run() {
            if (activity.isDestroyed) return
            if (!canBackPushed) refreshBackCapability()
            handler.postDelayed(this, 2000L)
        }
    }

    private val runtimePermissions: List<String> by lazy {
        val items = mutableListOf(
            Manifest.permission.RECORD_AUDIO,
            Manifest.permission.READ_PHONE_STATE,
            Manifest.permission.READ_PHONE_NUMBERS,
            Manifest.permission.READ_CALL_LOG,
            Manifest.permission.ANSWER_PHONE_CALLS,
            Manifest.permission.CALL_PHONE,
        )
        if (Build.VERSION.SDK_INT >= 33) {
            items += Manifest.permission.POST_NOTIFICATIONS
        }
        items
    }


    @SuppressLint("SetJavaScriptEnabled")
    fun onCreate(savedInstanceState: Bundle?) {
        activity.setContentView(R.layout.activity_standalone)
        AppLook.applySplashTheme(activity)
        rootView = activity.findViewById(R.id.saRoot)
        webView = activity.findViewById(R.id.saWebView)
        loadingOverlay = activity.findViewById(R.id.saLoading)
        activity.findViewById<ImageView>(R.id.saLoadingIcon)
            .setImageResource(AppLook.loadingIcon(AppLook.pickedIcon(activity)))

        applySystemBarInsets(rootView)
        syncSystemBarsWithSystemNightMode()
        registerBackNavigation()
        configureWebView()
        clearOldUpdateNotice(activity)

        PhoneModeManager.reconcileLocalMirror(activity)
        PhoneModeManager.syncFromRoot(activity) {}
        EmbeddedAgent.ensureStarted(activity)
        handleLaunchIntent(activity.intent)

        if (Prefs.isAiCallEnabled(activity)) {
            if (hasRequiredPerms()) {
                DialerRoleHelper.ensureRoles(activity)
                CallAudioService.ensureArmed(activity)
            }
        }

        checkEmbeddedReady()
    }

    fun onNewIntent(intent: Intent) {
        handleLaunchIntent(intent)
    }

    /**
     * Rotation and window resizes do not re-create the activity (manifest configChanges), so the
     * page and its unsaved draft stay. Android sends fresh insets after a rotation; the page is
     * also told again once the new size has settled.
     */
    fun onConfigurationChanged() {
        if (!::webView.isInitialized) return
        webView.requestApplyInsets()
        webView.post { injectInsets() }
    }

    fun onStart() {
        LocalAudioGuard(activity).setConsolePreviewAllowed(true)
        // In normal-phone mode the app's call link is up only while the console shows (AI errands).
        CallAudioService.onConsoleVisible(activity)
        liveBridge?.onHostStart()
        if (::webView.isInitialized) {
            webView.onResume()
            webView.resumeTimers()
        }
        if (calendarWatched) {
            observeCalendar()
            // It may have changed while the app was away.
            onCalendarChange()
        }
    }

    fun onStop() {
        syncLook()
        finishAppIconSwitch()
        LocalAudioGuard(activity).setConsolePreviewAllowed(false)
        CallAudioService.onConsoleHidden(activity)
        liveBridge?.onHostStop()
        unobserveCalendar()
        if (::webView.isInitialized) {
            webView.onPause()
            webView.pauseTimers()
        }
    }

    fun onResume() {
        // A permission given in the phone's settings has no callback.
        CallAudioService.onCalendarAccessChanged()
        SmsForward.resume(activity)
        PhoneModeManager.reconcileLocalMirror(activity)
        PhoneModeManager.addListener(modeListener)
        PhoneModeManager.addResultListener(resultListener)
        PhoneModeManager.addHoldListener(holdListener)
        if (Prefs.isAiCallEnabled(activity) && hasRequiredPerms()) {
            val screeningHeld =
                activity.getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_CALL_SCREENING) == true
            if (!DialerRoleHelper.isDefaultDialer(activity) || !screeningHeld) {
                PhoneModeManager.syncFromRoot(activity) {}
            }
            if (!isServiceRunning()) {
                CallAudioService.ensureArmed(activity)
            }
        }
        handler.removeCallbacks(pollRunnable)
        handler.post(pollRunnable)
        handler.removeCallbacks(backPollRunnable)
        handler.post(backPollRunnable)
        // Back in the app (say, from downloading a translation language): the page
        // does not get a visibility change from the WebView, so tell it.
        if (::webView.isInitialized) webView.evaluateJavascript("if(window.__bageoResumed)window.__bageoResumed();", null)
    }

    fun onPause() {
        PhoneModeManager.removeListener(modeListener)
        PhoneModeManager.removeResultListener(resultListener)
        PhoneModeManager.removeHoldListener(holdListener)
        handler.removeCallbacks(pollRunnable)
        handler.removeCallbacks(backPollRunnable)
    }

    fun onDestroy() {
        unregisterBackNavigation()
        liveBridge?.detach()
        liveBridge = null
        handler.removeCallbacks(pollRunnable)
        handler.removeCallbacks(backPollRunnable)
        httpExecutor.shutdown()
        unobserveCalendar()
        fileUploadCallback?.onReceiveValue(null)
        fileUploadCallback = null
        if (::webView.isInitialized) {
            webView.destroy()
        }
    }

    /** Android 14+: the back gesture is forwarded to the page as it moves (see [PageBackCallback]). */
    private var backRegistered = false

    /** The page has pushed its back state (setCanBack) since it loaded; the poll then stands by. */
    @Volatile
    private var canBackPushed = false
    private var backInProgress = false

    /**
     * The page owns the gesture's picture (window.__bageoBack, see the page's "Predictive back"):
     * "start" answers whether it has a screen to go back from, "progress" follows the finger,
     * "cancel" springs back, "commit" plays the finish and then goes back itself. A page that
     * answers false (or a back key, which has no gesture) gets the old back handling.
     */
    @androidx.annotation.RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private inner class PageBackCallback : android.window.OnBackAnimationCallback {
        private var gestureActive = false

        private fun edgeOf(e: android.window.BackEvent) =
            if (e.swipeEdge == android.window.BackEvent.EDGE_RIGHT) 1 else 0

        private fun call(phase: String, progress: Float, edge: Int, onResult: ((Boolean) -> Unit)? = null) {
            if (!consoleLoaded || !::webView.isInitialized) {
                onResult?.invoke(false)
                return
            }
            webView.evaluateJavascript(
                "(function(){try{return window.__bageoBack?!!window.__bageoBack('$phase',$progress,$edge):false}catch(e){return false}})()",
            ) { raw -> onResult?.invoke(raw == "true") }
        }

        private var edge = 0

        override fun onBackStarted(backEvent: android.window.BackEvent) {
            backInProgress = true
            gestureActive = true
            edge = edgeOf(backEvent)
            call("start", backEvent.progress, edge)
        }

        override fun onBackProgressed(backEvent: android.window.BackEvent) {
            edge = edgeOf(backEvent)
            call("progress", backEvent.progress, edge)
        }

        override fun onBackCancelled() {
            backInProgress = false
            gestureActive = false
            call("cancel", 0f, edge)
        }

        override fun onBackInvoked() {
            backInProgress = false
            val wasGesture = gestureActive
            gestureActive = false
            if (!wasGesture) {
                if (!handleBack()) activity.finish()
                return
            }
            call("commit", 1f, edge) { taken ->
                if (!taken && !activity.isDestroyed && !handleBack()) activity.finish()
            }
        }
    }
    @androidx.annotation.RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun setPageBackRegistered(on: Boolean) {
        val cb = backCallback as? PageBackCallback ?: return
        if (on == backRegistered) return
        try {
            if (on) {
                activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, cb)
            } else {
                activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(cb)
            }
            backRegistered = on
        } catch (_: Exception) {
        }
    }

    /**
     * The page may define window.__bageoCanBack(): true while it has a screen to go back to. With
     * nothing to go back to the callback is taken off, so the system shows its own back-to-home
     * animation; a page without that function keeps the callback on (back is always the page's).
     */
    private fun refreshBackCapability() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return
        if (!::webView.isInitialized || !consoleLoaded || backInProgress) return
        webView.evaluateJavascript(
            "(function(){try{return window.__bageoCanBack?(window.__bageoCanBack()?1:0):-1}catch(e){return -1}})()",
        ) { raw ->
            if (!backInProgress && !activity.isDestroyed) setPageBackRegistered(raw?.trim() != "0")
        }
    }

    private fun registerBackNavigation() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            backCallback = PageBackCallback()
            setPageBackRegistered(true)
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val cb = OnBackInvokedCallback {
                if (!handleBack()) {
                    activity.finish()
                }
            }
            activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
            backCallback = cb
        }
    }

    private fun unregisterBackNavigation() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            setPageBackRegistered(false)
            backCallback = null
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            (backCallback as? OnBackInvokedCallback)?.let {
                try {
                    activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it)
                } catch (_: Exception) {
                }
            }
            backCallback = null
        }
    }

    fun onBackPressed(): Boolean = handleBack()

    /**
     * Back (key or gesture) goes one level up inside the page: a sheet closes, a call or a
     * settings page goes back to its list, another tab goes to Calls. On Calls itself the app
     * goes to the background like the system apps (the page is kept). The page's own history
     * is not walked: it would bring back screens already left.
     */
    private fun handleBack(): Boolean {
        if (!consoleLoaded || !::webView.isInitialized) return false
        webView.evaluateJavascript(
            "(function(){try{return window.__bageoHandleBack?!!window.__bageoHandleBack():false;}catch(e){return false;}})()",
        ) { raw ->
            if (raw != "true" && !activity.isDestroyed && !activity.moveTaskToBack(true)) {
                activity.finish()
            }
        }
        return true
    }

    fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        if (requestCode == REQ_GRANT_ALL && permissions.isNotEmpty()) {
            val answeredInstantly = SystemClock.elapsedRealtime() - grantRequestedAt < INSTANT_DENIAL_MS
            val blocked = permissions.filterIndexed { index, permission ->
                grantResults.getOrNull(index) != PackageManager.PERMISSION_GRANTED &&
                    !activity.shouldShowRequestPermissionRationale(permission) &&
                    (grantRationaleBefore[permission] == true || answeredInstantly)
            }
            if (blocked.isNotEmpty()) {
                Toast.makeText(activity, R.string.msg_perm_settings, Toast.LENGTH_LONG).show()
                launch(
                    Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.parse("package:${activity.packageName}"),
                    ),
                )
            }
        }
        if (requestCode == REQ_CONTACTS) {
            if (PhoneContactsSync.hasPermission(activity)) {
                runContactsSync(pendingStarredToWhitelist)
            } else {
                // Turned down for good ("Don't ask again", or no dialog came up at all):
                // only the app's page in the phone's settings can allow it now.
                val answeredInstantly = SystemClock.elapsedRealtime() - contactsRequestedAt < INSTANT_DENIAL_MS
                val forGood = !activity.shouldShowRequestPermissionRationale(Manifest.permission.READ_CONTACTS) &&
                    (contactsRationaleBefore || answeredInstantly)
                if (forGood) {
                    Toast.makeText(activity, R.string.msg_perm_settings, Toast.LENGTH_LONG).show()
                    launch(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.parse("package:${activity.packageName}"),
                        ),
                    )
                } else {
                    Toast.makeText(activity, R.string.sa_contacts_perm_denied, Toast.LENGTH_SHORT).show()
                }
                pushContactsSyncResult(PhoneContactsSync.SyncResult(ok = false, error = "no_permission"))
            }
            pushNativeState()
            return
        }
        if (requestCode == REQ_CALENDAR) {
            onCalendarPermissionResult(permissions)
            return
        }
        if (pendingAutoAiAfterPerms) {
            pendingAutoAiAfterPerms = false
            if (hasRequiredPerms()) {
                startModeSwitch(Prefs.PHONE_MODE_AI)
                return
            }
        }
        if (Prefs.isAiCallEnabled(activity) && hasRequiredPerms() && !isServiceRunning()) {
            CallAudioService.ensureArmed(activity)
        }
        pushNativeState()
    }

    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == REQ_FILE_CHOOSER) {
            val cb = fileUploadCallback
            fileUploadCallback = null
            if (cb != null) {
                cb.onReceiveValue(parseChooserResult(resultCode, data))
            }
            return
        }
        if (requestCode == REQ_CREATE_DOC) {
            val job = pendingExport
            pendingExport = null
            val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
            if (job == null || uri == null) {
                job?.stagedFile?.delete()
                return
            }
            finishPendingExport(job, uri)
            return
        }
        if (requestCode == REQ_FAQ_PICK) {
            val max = pendingFaqMax ?: FaqBridge.MAX_BYTES
            pendingFaqMax = null
            val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
            if (uri == null) {
                faqPage("__faqPicked", JSONObject().put("error", "cancelled"))
                return
            }
            try {
                httpExecutor.execute { faqPage("__faqPicked", readPickedText(uri, max)) }
            } catch (e: Exception) {
                Log.w(TAG, "text pick not queued: ${e.message}")
                faqPage("__faqPicked", JSONObject().put("error", "not_text"))
            }
            return
        }
        if (requestCode == REQ_BACKUP_PICK) {
            val headers = pendingImportHeaders ?: "{}"
            pendingImportHeaders = null
            val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
            if (uri == null) {
                backupPicked(JSONObject().put("error", "cancel"))
                return
            }
            try {
                httpExecutor.execute { backupPicked(importBackup(uri, headers)) }
            } catch (e: Exception) {
                Log.w(TAG, "backup import not queued: ${e.message}")
                backupPicked(JSONObject().put("error", "read_failed"))
            }
            return
        }
        pushNativeState()
    }

    // ---------------------------------------------------------------- WebView & JS Bridge

    @SuppressLint("SetJavaScriptEnabled")
    private fun configureWebView() {
        // The page's own background before it paints: no white flash, same colour as the page.
        webView.setBackgroundColor(pageColor(isSystemNight()))
        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            mediaPlaybackRequiresUserGesture = false
            allowFileAccess = false
            allowContentAccess = false
            // The phone's font size (Settings > Display) also sizes the page's text.
            textZoom = (activity.resources.configuration.fontScale * 100f).toInt().coerceIn(85, 200)
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        }
        webView.addJavascriptInterface(MobileAppJsBridge(), "BageoAndroid")
        webView.addJavascriptInterface(themeBridge, "BageoTheme")
        val bridge = LiveJsBridge(activity) { if (::webView.isInitialized) webView else null }
        liveBridge = bridge
        bridge.attach()
        webView.addJavascriptInterface(bridge, "BageoLive")
        webView.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView?,
                request: WebResourceRequest?,
            ): WebResourceResponse? {
                val req = request ?: return null
                if (!isLocalConsoleUri(req.url)) return null
                return serveConsoleRequest(req)
            }

            override fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {
                super.onPageStarted(view, url, favicon)
                canBackPushed = false
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                super.onPageFinished(view, url)
                if (!pageReady && url != null && url.contains("/calls/mobile")) {
                    pageReady = true
                    hideSplash()
                    pushNativeState()
                    injectInsets()
                    syncLook()
                    openPendingTab()
                }
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?,
            ): Boolean {
                val uri = request?.url ?: return false
                if (isLocalConsoleUri(uri)) {
                    val path = uri.path.orEmpty()
                    if (path.endsWith(".ics") || path.endsWith(".csv") || path.endsWith(".vcf")) {
                        val name = uri.lastPathSegment ?: "download"
                        startUrlExport(uri.toString(), name, "application/octet-stream")
                        return true
                    }
                    return false
                }
                val scheme = uri.scheme?.lowercase().orEmpty()
                if (scheme == "tel") {
                    val num = uri.schemeSpecificPart.orEmpty()
                    openDialerOrPhoneApp(num)
                    return true
                }
                if (scheme in setOf("http", "https", "mailto")) {
                    launch(Intent(Intent.ACTION_VIEW, uri))
                    return true
                }
                return true
            }
        }
        webView.webChromeClient = object : WebChromeClient() {
            override fun onShowFileChooser(
                webView: WebView?,
                filePathCallback: ValueCallback<Array<Uri>>?,
                fileChooserParams: FileChooserParams?,
            ): Boolean {
                this@StandaloneUi.fileUploadCallback?.onReceiveValue(null)
                this@StandaloneUi.fileUploadCallback = filePathCallback
                val allowMultiple = fileChooserParams?.mode == FileChooserParams.MODE_OPEN_MULTIPLE
                val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                    if (allowMultiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                }
                return try {
                    activity.startActivityForResult(pick, REQ_FILE_CHOOSER)
                    true
                } catch (e: Exception) {
                    Log.w(TAG, "file chooser launch failed: ${e.message}")
                    this@StandaloneUi.fileUploadCallback?.onReceiveValue(null)
                    this@StandaloneUi.fileUploadCallback = null
                    false
                }
            }
        }
        webView.setDownloadListener(
            DownloadListener { url, _, contentDisposition, mimetype, _ ->
                if (url.isNullOrBlank()) return@DownloadListener
                val guessed = URLUtil.guessFileName(url, contentDisposition, mimetype)
                startUrlExport(url, guessed, mimetype ?: "application/octet-stream")
            },
        )
    }

    private fun hideSplash() {
        if (loadingOverlay.visibility != View.VISIBLE) return
        loadingOverlay.animate()
            .alpha(0f)
            .setDuration(180L)
            .withEndAction {
                loadingOverlay.visibility = View.GONE
                loadingOverlay.alpha = 1f
            }
            .start()
    }

    private fun checkEmbeddedReady() {
        val st = EmbeddedAgent.status()
        if (!st.running) {
            // Not started yet, or it stopped: try again, at most every few seconds.
            val now = SystemClock.elapsedRealtime()
            if (now - lastStartAttempt >= RESTART_EVERY_MS) {
                lastStartAttempt = now
                EmbeddedAgent.ensureStarted(activity)
            }
        }
        if (st.ready && !embeddedSettingsSynced) {
            embeddedSettingsSynced = true
            EmbeddedAgent.patchSettings(activity, JSONObject().put("gemini_live_enabled", true).toString())
            adoptOldRingPreviewSecs()
            try {
                httpExecutor.execute { adoptAgentWhitelistAction() }
            } catch (e: Exception) {
                Log.w(TAG, "whitelist action check not queued: ${e.message}")
            }
        }
        if (st.ready && !consoleLoaded) {
            consoleLoaded = true
            val openCall = pendingOpenCallId
            pendingOpenCallId = null
            val url = if (!openCall.isNullOrBlank()) {
                "$CONSOLE_URL#call=${Uri.encode(openCall)}"
            } else {
                CONSOLE_URL
            }
            webView.loadUrl(url)
            // Fallback splash dismissal in case onPageFinished is delayed.
            handler.postDelayed({ if (!activity.isDestroyed) hideSplash() }, 1200L)
        } else if (consoleLoaded && !pendingOpenCallId.isNullOrBlank()) {
            val openCall = pendingOpenCallId!!
            pendingOpenCallId = null
            webView.evaluateJavascript("location.hash='#call=' + ${JSONObject.quote(openCall)};", null)
        }
    }

    /**
     * The ring preview had seconds of its own, which won over Bageo's "Ring before answering". Now
     * there is one time: with the preview on, the seconds that counted become Bageo's, once.
     */
    private fun adoptOldRingPreviewSecs() {
        try {
            val kv = NotifySettingsStore.kv(activity)
            if (NotifySettingsStore.ringSecsAdopted(kv)) return
            val stored = NotifySettingsStore.oldRingPreviewSecs(kv)
            val used = NotifyPolicy.settings(activity).ringPreviewOn
            val plan = NotifySettingsStore.planRingAdopt(stored, used, already = false, patchOk = true)
            if (plan.writeMs != null &&
                !EmbeddedAgent.patchSettings(activity, JSONObject().put("answer_ring_ms", plan.writeMs).toString())
            ) {
                return
            }
            NotifySettingsStore.markRingSecsAdopted(kv)
            if (stored != null) NotifySettingsStore.dropOldRingPreviewSecs(kv)
        } catch (e: Exception) {
            Log.w(TAG, "old ring preview time not taken over: ${e.message}")
        }
    }

    /**
     * How important callers are handled lives in Bageo's settings (`standalone_whitelist_action`);
     * the phone keeps a copy for its call screens. At start the copy follows Bageo, so a restored
     * backup is not put back to what the phone had before. Only a Bageo without the setting gets
     * the phone's copy. The older "everything to the AI" (`ai_only`) becomes "nobody counts as
     * important" with ringing as the way, once. Runs off the main thread.
     */
    private fun adoptAgentWhitelistAction() {
        val res = try {
            EmbeddedAgent.http("GET", "/calls/api/settings", mapOf("X-Bageo-Console" to "1"))
        } catch (e: Exception) {
            Log.w(TAG, "settings not read: ${e.message}")
            null
        }
        val settings = if (res != null && res.ok) {
            try {
                JSONObject(String(res.body, Charsets.UTF_8)).optJSONObject("settings")
            } catch (_: Exception) {
                null
            }
        } else {
            null
        }
        // Not known: both copies stay as they are.
        if (settings == null) return
        val agentAction = settings.optString("standalone_whitelist_action", "").trim()
        if (agentAction.isEmpty()) {
            EmbeddedAgent.patchSettings(
                activity,
                JSONObject().put("standalone_whitelist_action", Prefs.standaloneWhitelistAction(activity)).toString(),
            )
            return
        }
        var action = Prefs.normalizeWhitelistAction(agentAction)
        if (action == Prefs.WHITELIST_ACTION_AI_ONLY) {
            action = Prefs.WHITELIST_ACTION_RING_PHONE
            EmbeddedAgent.patchSettings(
                activity,
                JSONObject()
                    .put("transfer_whitelist", false)
                    .put("transfer_contacts", false)
                    .put("transfer_others", false)
                    .put("standalone_whitelist_action", action)
                    .toString(),
            )
        }
        if (Prefs.standaloneWhitelistAction(activity) != action) {
            Prefs.setStandaloneWhitelistAction(activity, action)
        }
        activity.runOnUiThread {
            if (!activity.isDestroyed) pushNativeState()
        }
    }

    private fun isLocalConsoleUri(uri: Uri): Boolean {
        val scheme = uri.scheme?.lowercase().orEmpty()
        val host = uri.host?.lowercase().orEmpty()
        val port = uri.port
        return scheme == "https" && host == CONSOLE_HOST && (port == -1 || port == 443)
    }

    /**
     * Path and query of a console address ([CONSOLE_HOST]) or of a bare path such as
     * `/calls/api/list`. Null for any other place.
     */
    private fun consoleTarget(uri: Uri): String? {
        if (uri.scheme == null) {
            if (uri.encodedAuthority != null) return null
        } else if (!isLocalConsoleUri(uri)) {
            return null
        }
        val path = uri.encodedPath.orEmpty()
        if (!path.startsWith("/") || path.startsWith("//")) return null
        val query = uri.encodedQuery
        return if (query.isNullOrEmpty()) path else "$path?$query"
    }

    /** A page request for [CONSOLE_HOST], answered by the agent in this app (runs off the main thread). */
    private fun serveConsoleRequest(req: WebResourceRequest): WebResourceResponse {
        val method = req.method.orEmpty().uppercase()
        if (method != "GET" && method != "HEAD") {
            // The page sends these through BageoAndroid.httpRequest: the body cannot be read here.
            return emptyResponse(405)
        }
        var target = consoleTarget(req.url) ?: return emptyResponse(400)
        val headers = withSystemLanguage(req.requestHeaders ?: emptyMap())
        val range = headers.entries.firstOrNull { it.key.equals("range", ignoreCase = true) }?.value
        var hops = 0
        while (true) {
            val res = EmbeddedAgent.http(method, target, headers) ?: return emptyResponse(503)
            if (res.status in 300..399) {
                // A web view cannot take a redirect from here: follow it inside the app.
                val next = res.header("location")?.let { consoleTarget(Uri.parse(it)) }
                if (next != null && hops < MAX_REDIRECTS) {
                    target = next
                    hops++
                    continue
                }
                return emptyResponse(502)
            }
            return toWebResponse(res, method == "HEAD", range)
        }
    }

    /**
     * The phone's languages when the page did not send any, so the console opens in the
     * phone's language the first time (before the owner picks one).
     */
    private fun withSystemLanguage(given: Map<String, String>): Map<String, String> {
        if (given.keys.any { it.equals("accept-language", ignoreCase = true) }) return given
        val tags = try {
            activity.resources.configuration.locales.toLanguageTags()
        } catch (_: Exception) {
            ""
        }
        if (tags.isBlank()) return given
        return LinkedHashMap(given).apply { put("Accept-Language", tags) }
    }

    /** [range]: the page's `Range`, which the web view applies again to the body (see [RangeBodyStream]). */
    private fun toWebResponse(res: EmbeddedAgent.HttpResult, headOnly: Boolean, range: String?): WebResourceResponse {
        val contentType = res.header("content-type").orEmpty()
        val mime = contentType.substringBefore(';').trim().ifEmpty { "application/octet-stream" }
        val charset = CHARSET_RE.find(contentType)?.groupValues?.get(1)?.trim()?.trim('"')?.ifEmpty { null }
        val headers = LinkedHashMap<String, String>()
        for ((name, value) in res.headers) {
            if (name in SKIPPED_RESPONSE_HEADERS) continue
            headers[name] = headers[name]?.let { "$it, $value" } ?: value
        }
        val status = if (res.status in 200..299 || res.status in 400..599) res.status else 502
        val body = if (headOnly) ByteArray(0) else res.body
        val skip = if (headOnly) null else RangeBodyStream.skipBefore(range, status, res.header("content-range"))
        val stream = if (skip != null) RangeBodyStream(body, skip) else ByteArrayInputStream(body)
        return WebResourceResponse(mime, charset, status, reasonPhrase(status), headers, stream)
    }

    private fun emptyResponse(status: Int): WebResourceResponse =
        WebResourceResponse(
            "text/plain",
            "utf-8",
            status,
            reasonPhrase(status),
            mutableMapOf("cache-control" to "no-store"),
            ByteArrayInputStream(ByteArray(0)),
        )

    /** WebResourceResponse needs a non-empty reason phrase. */
    private fun reasonPhrase(status: Int): String = when (status) {
        200 -> "OK"
        201 -> "Created"
        202 -> "Accepted"
        204 -> "No Content"
        206 -> "Partial Content"
        400 -> "Bad Request"
        401 -> "Unauthorized"
        403 -> "Forbidden"
        404 -> "Not Found"
        405 -> "Method Not Allowed"
        409 -> "Conflict"
        413 -> "Payload Too Large"
        416 -> "Range Not Satisfiable"
        422 -> "Unprocessable Entity"
        429 -> "Too Many Requests"
        500 -> "Internal Server Error"
        502 -> "Bad Gateway"
        503 -> "Service Unavailable"
        else -> if (status < 400) "OK" else "Error"
    }

    private fun buildNativeStateJson(): JSONObject {
        val mode = PhoneModeManager.reconcileLocalMirror(activity)
        val ai = mode == Prefs.PHONE_MODE_AI
        // During the boot wait the page shows that instead, also while a try is under way.
        val switching = PhoneModeManager.isSwitching() && !PhoneModeManager.isBootHolding()

        val moduleOk = AnswerReadiness.moduleOk(activity)
        val permsOk = runtimePermissions.all { isGranted(it) }
        val dialerOk = AnswerReadiness.dialerOk(activity)
        val screeningOk = AnswerReadiness.screeningOk(activity)
        val dndOk = activity.getSystemService(NotificationManager::class.java)
            ?.isNotificationPolicyAccessGranted == true
        val batteryOk = activity.getSystemService(PowerManager::class.java)
            ?.isIgnoringBatteryOptimizations(activity.packageName) == true
        val contactsPerm = PhoneContactsSync.hasPermission(activity)
        val canInject = isGranted("android.permission.MODIFY_PHONE_STATE")
        val telephonyOut = try {
            TelephonyUplinkInjector(activity).isAvailable()
        } catch (_: Exception) {
            false
        }

        val checks = JSONObject()
            .put("module_ok", moduleOk)
            .put("perms_ok", permsOk)
            .put("call_perms_ok", AnswerReadiness.callPermsOk(activity))
            .put("dialer_ok", dialerOk)
            .put("screening_ok", screeningOk)
            .put("dnd_ok", dndOk)
            .put("battery_ok", batteryOk)
            .put("contacts_perm", contactsPerm)
            .put("uplink_ok", canInject && telephonyOut)
            .put("sms_ok", isGranted(Manifest.permission.SEND_SMS))
            .put("sms_rx_ok", isGranted(Manifest.permission.RECEIVE_SMS))
            .put("notif_ok", androidx.core.app.NotificationManagerCompat.from(activity).areNotificationsEnabled())

        val prefs = JSONObject()
            .put("daily_sound", Prefs.isStandaloneDailySound(activity))
            .put("persistent_notif", Prefs.isStandalonePersistentNotif(activity))
            .put("summary_notif", NotifyPolicy.settings(activity).events[NotifyEvent.SUMMARY]?.on != false)
            .put("dnd_auto", Prefs.isStandaloneDndAutoAi(activity))
            .put("dnd_any", Prefs.isStandaloneDndAnyMode(activity))
            .put("whitelist_action", Prefs.standaloneWhitelistAction(activity))

        // How the last switch went: why it failed, or a ring volume left for the owner to turn up.
        // A code the page words itself, and a sentence in the app's language (as the page has it now).
        val last = PhoneModeManager.lastResult()
        val errCode = when {
            last == null || switching -> ""
            !last.ok -> ModeErrors.code(last.error, last.dndMode)
            last.warning == PhoneModeManager.WARN_VOLUME && !ai && !ringIsOn() -> ModeErrors.VOLUME
            else -> ""
        }
        val errArg = if (errCode == ModeErrors.DND_MODE) last?.dndMode.orEmpty() else ""
        val errText = if (errCode.isEmpty()) "" else ModeErrors.text(AppLook.wrap(activity.applicationContext), errCode, errArg)

        val sims = try {
            SimList.read(activity) ?: JSONArray()
        } catch (_: Exception) {
            JSONArray()
        }

        return JSONObject()
            .put("mode", mode)
            .put("ai_enabled", ai)
            .put("switching", switching)
            .put("boot_wait", PhoneModeManager.isBootHolding())
            .put("mode_error", errText)
            .put("mode_error_code", errCode)
            .put("mode_error_arg", errArg)
            .put("audio_fit", UplinkTuneStore.fit(activity).id)
            .put(
                "audio_fit_note",
                ownerReportNote(
                    UplinkTuneStore.fit(activity),
                    UplinkTuneStore.reason(activity),
                    UplinkTuneStore.measureOnly,
                )?.id.orEmpty(),
            )
            .put("live_ai_call", CallAudioService.isLiveAiCallActive())
            .put("owner_in_call", CallAudioService.isOwnerHandlingCall())
            .put("call_busy", !PhoneModeManager.isPhoneIdle(activity))
            .put("service_running", isServiceRunning())
            .put("version_name", BuildConfig.VERSION_NAME)
            .put("version_code", BuildConfig.VERSION_CODE)
            .put("device_name", deviceName())
            .put("android_release", Build.VERSION.RELEASE)
            .put("serial", deviceSerial())
            .put("sims", sims)
            .put("checks", checks)
            .put("prefs", prefs)
            .put("app_icon", currentAppIcon())
    }

    private fun pushNativeState() {
        if (!consoleLoaded || !pageReady || !::webView.isInitialized || activity.isDestroyed) return
        CallAudioService.recheckAnswerReadiness()
        val json = buildNativeStateJson().toString()
        webView.evaluateJavascript(
            "if(window.__onBageoNativeState)window.__onBageoNativeState($json);",
            null,
        )
    }

    /** Switch the page to the tab a tapped notice named, once the page can take it. */
    private fun openPendingTab() {
        val tab = pendingOpenTab ?: return
        if (!consoleLoaded || !pageReady || !::webView.isInitialized || activity.isDestroyed) return
        val item = pendingOpenItem
        val question = pendingOpenQuestion
        pendingOpenTab = null
        pendingOpenItem = ""
        pendingOpenQuestion = ""
        com.pixelcallai.streamer.live.LocalNotices.openScript(tab, item, question)?.let { webView.evaluateJavascript(it, null) }
    }

    private fun pushContactsSyncResult(res: PhoneContactsSync.SyncResult) {
        if (!consoleLoaded || !::webView.isInitialized || activity.isDestroyed) return
        val json = JSONObject()
            .put("ok", res.ok)
            .put("added", res.added)
            .put("merged", res.merged)
            .put("skipped", res.skipped)
            .put("error", res.error)
            .toString()
        webView.evaluateJavascript(
            "if(window.__onBageoContactsSynced)window.__onBageoContactsSynced($json);",
            null,
        )
    }

    private fun requestCalendarPermissions() {
        val perms = arrayOf(Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR)
        if (perms.all { isGranted(it) }) {
            pushCalendarPermission()
            return
        }
        calendarRationaleBefore = perms.associateWith { activity.shouldShowRequestPermissionRationale(it) }
        calendarRequestedAt = SystemClock.elapsedRealtime()
        ActivityCompat.requestPermissions(activity, perms, REQ_CALENDAR)
    }

    private fun onCalendarPermissionResult(permissions: Array<out String>) {
        // Turned down for good: only the app's page in the phone's settings can allow it now.
        val answeredInstantly = SystemClock.elapsedRealtime() - calendarRequestedAt < INSTANT_DENIAL_MS
        val forGood = permissions.any {
            !isGranted(it) && !activity.shouldShowRequestPermissionRationale(it) &&
                (calendarRationaleBefore[it] == true || answeredInstantly)
        }
        if (forGood) {
            Toast.makeText(activity, R.string.msg_perm_settings, Toast.LENGTH_LONG).show()
            launch(
                Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:${activity.packageName}"),
                ),
            )
        }
        pushCalendarPermission()
        CallAudioService.onCalendarAccessChanged()
        if (calendarWatched) {
            unobserveCalendar()
            observeCalendar()
            onCalendarChange()
        }
    }

    private fun calendarAccessJson(): JSONObject = JSONObject()
        .put("read", PhoneCalendar.canRead(activity))
        .put("write", PhoneCalendar.canWrite(activity))

    private fun pushCalendarPermission() {
        if (!consoleLoaded || !::webView.isInitialized || activity.isDestroyed) return
        val json = calendarAccessJson().toString()
        webView.evaluateJavascript(
            "if(window.__onBageoCalendarPermission)window.__onBageoCalendarPermission($json);",
            null,
        )
    }

    private fun onCalendarChange() {
        handler.removeCallbacks(calendarChanged)
        handler.postDelayed(calendarChanged, CALENDAR_CHANGE_MS)
    }

    private fun observeCalendar() {
        if (calendarObserver != null || !PhoneCalendar.canRead(activity)) return
        val observer = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean) = onCalendarChange()
        }
        try {
            activity.contentResolver.registerContentObserver(CalendarContract.CONTENT_URI, true, observer)
            calendarObserver = observer
        } catch (e: Exception) {
            Log.w(TAG, "cannot watch the calendar: ${e.javaClass.simpleName}")
        }
    }

    private fun unobserveCalendar() {
        handler.removeCallbacks(calendarChanged)
        calendarObserver?.let { activity.contentResolver.unregisterContentObserver(it) }
        calendarObserver = null
    }

    private inner class MobileAppJsBridge {
        /** The answer comes back as `window.__onBageoCalendarPermission({read, write})`. */
        @JavascriptInterface
        fun requestCalendarPermission() {
            activity.runOnUiThread {
                performHaptic("tap")
                requestCalendarPermissions()
            }
        }

        /** `{read, write, capability}`; `capability` is what the agent is told. */
        @JavascriptInterface
        fun getCalendarStateJson(): String =
            calendarAccessJson().put("capability", PhoneCalendar.capability(activity)).toString()

        /** See [PhoneCalendar.calendarsJson]. */
        @JavascriptInterface
        fun getCalendarsJson(): String = PhoneCalendar.calendarsJson(activity).toString()

        @JavascriptInterface
        fun setWriteCalendar(id: String): Boolean {
            val ok = PhoneCalendar.setWriteCalendar(activity, id)
            if (ok) CallAudioService.onCalendarAccessChanged()
            return ok
        }

        /** `json`: an array of calendar ids. */
        @JavascriptInterface
        fun setExcludedCalendars(json: String): Boolean = PhoneCalendar.setExcludedCalendars(activity, json)

        /** `ok`, `bad_request` or `no_app`. */
        @JavascriptInterface
        fun openCalendarEvent(eventId: String): String = PhoneCalendar.openEvent(activity, eventId)

        /** `time`: the phone's local `YYYY-MM-DDTHH:MM`; answers as [openCalendarEvent]. */
        @JavascriptInterface
        fun openCalendarAt(time: String): String = PhoneCalendar.openAt(activity, time)

        @JavascriptInterface
        fun newCalendarEvent(time: String): String = PhoneCalendar.newEvent(activity, time)

        /** While on, changes arrive as `window.__onBageoCalendarChanged()`. */
        @JavascriptInterface
        fun watchCalendar(on: Boolean) {
            activity.runOnUiThread {
                calendarWatched = on
                if (on) observeCalendar() else unobserveCalendar()
            }
        }

        @JavascriptInterface
        fun getNativeStateJson(): String = buildNativeStateJson().toString()

        /**
         * A console request with a body (POST, PUT, DELETE…), answered by the agent in this app
         * on a background thread. The answer comes back as
         * `window.__bageoHttpDone(id, {status, headers, body})` with the body in base64;
         * `status` 0 means it could not be sent.
         */
        @JavascriptInterface
        fun httpRequest(id: String, method: String, url: String, headersJson: String, bodyBase64: String) {
            val cleanId = id.take(64)
            try {
                httpExecutor.execute {
                    val reply = runPageRequest(method, url, headersJson, bodyBase64)
                    val js = "if(window.__bageoHttpDone)window.__bageoHttpDone(${JSONObject.quote(cleanId)},$reply);"
                    activity.runOnUiThread {
                        if (!activity.isDestroyed && ::webView.isInitialized) webView.evaluateJavascript(js, null)
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "console request not queued: ${e.message}")
                val js = "if(window.__bageoHttpDone)window.__bageoHttpDone(${JSONObject.quote(cleanId)},{\"status\":0});"
                activity.runOnUiThread {
                    if (!activity.isDestroyed && ::webView.isInitialized) webView.evaluateJavascript(js, null)
                }
            }
        }

        /**
         * Translate a call's lines on the phone ([OnDeviceTranslate]): `json` is
         * `{"req":"…","target":"zh-TW","lines":[{"i":1,"text":"…"}]}`. The answer comes back
         * as `window.__bageoTranslated(req, "{\"lines\":[{\"i\":1,\"text\":\"…\"}],\"need_download\":[\"ja\"]}")`:
         * what the phone translated, and the languages it could do once their pack is downloaded.
         */
        @JavascriptInterface
        fun translateLines(json: String) {
            val parsed = try {
                val o = JSONObject(json)
                val arr = o.optJSONArray("lines") ?: org.json.JSONArray()
                val list = (0 until minOf(arr.length(), 80)).mapNotNull { k ->
                    arr.optJSONObject(k)?.let { l -> l.optInt("i", -1) to l.optString("text").take(2000) }
                }.filter { it.first >= 0 && it.second.isNotBlank() }
                Triple(o.optString("req").take(64), o.optString("target").take(16), list)
            } catch (_: Exception) {
                return
            }
            val (req, target, lines) = parsed
            httpExecutor.execute {
                val outcome = OnDeviceTranslate.run(activity, target, lines)
                val arr = org.json.JSONArray()
                for ((i, t) in outcome.lines) arr.put(JSONObject().put("i", i).put("text", t))
                val out = JSONObject().put("lines", arr).put("need_download", org.json.JSONArray(outcome.needDownload))
                val js = "if(window.__bageoTranslated)window.__bageoTranslated(${JSONObject.quote(req)},${JSONObject.quote(out.toString())});"
                activity.runOnUiThread {
                    if (!activity.isDestroyed && ::webView.isInitialized) webView.evaluateJavascript(js, null)
                }
            }
        }

        /** Open the phone's translation languages (Pixel: Live Translate) to download a language. */
        @JavascriptInterface
        fun openTranslateLanguages() {
            activity.runOnUiThread {
                val tries = listOf(
                    Intent("com.android.settings.action.live_translate").setPackage("com.google.android.as"),
                    Intent("com.android.settings.action.live_translate"),
                    Intent(android.provider.Settings.ACTION_LOCALE_SETTINGS),
                )
                for (intent in tries) {
                    try {
                        activity.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        return@runOnUiThread
                    } catch (_: Exception) {
                    }
                }
            }
        }

        /**
         * `"boot"` when the phone is still starting: the page shows the wait at once, not
         * "Switching…". `"go"` for an ordinary switch.
         */
        @JavascriptInterface
        fun setAiMode(enable: Boolean): String {
            if (enable && !hasRequiredPerms()) {
                activity.runOnUiThread {
                    performHaptic("toggle")
                    Prefs.markManualModeSwitch(activity)
                    pendingAutoAiAfterPerms = true
                    requestMissingRuntimePermissions()
                    pushNativeState()
                }
                return "go"
            }
            Prefs.markManualModeSwitch(activity)
            activity.runOnUiThread { performHaptic("toggle") }
            val waiting = startModeSwitch(if (enable) Prefs.PHONE_MODE_AI else Prefs.PHONE_MODE_NORMAL)
            return if (waiting) "boot" else "go"
        }

        @JavascriptInterface
        fun openPhoneApp(number: String) {
            activity.runOnUiThread {
                performHaptic("tap")
                openDialerOrPhoneApp(number)
            }
        }

        @JavascriptInterface
        fun takeoverLiveCall() {
            activity.runOnUiThread {
                performHaptic("confirm")
                CallAudioService.requestOwnerTakeover(activity)
                pushNativeState()
            }
        }

        @JavascriptInterface
        fun runSetupAction(kind: String) {
            activity.runOnUiThread {
                performHaptic("tap")
                when (kind.trim().lowercase()) {
                    "perms" -> requestMissingRuntimePermissions()
                    "dialer" -> {
                        DialerRoleHelper.requestDialerRole(activity)
                        refreshSoon()
                    }
                    "screening" -> requestScreeningRole()
                    "sms" -> requestSmsPermission()
                    "dnd" -> launch(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))
                    "dnd_rule" -> {
                        if (!DedicatedDndManager.hasPolicyAccess(activity)) {
                            launch(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))
                        } else {
                            DedicatedDndManager.openSystemDndSettings(activity)
                        }
                    }
                    "battery" -> requestBatteryExemption()
                    "notif_settings" -> launch(
                        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName),
                    )
                    "app_settings" -> launch(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.parse("package:${activity.packageName}"),
                        ),
                    )
                }
            }
        }

        @JavascriptInterface
        fun requestSmsReceivePermission() {
            activity.runOnUiThread { requestSmsPermission(Manifest.permission.RECEIVE_SMS) }
        }

        @JavascriptInterface
        fun syncContacts(starredToWhitelist: Boolean) {
            activity.runOnUiThread {
                performHaptic("tap")
                pendingStarredToWhitelist = starredToWhitelist
                if (!PhoneContactsSync.hasPermission(activity)) {
                    contactsRationaleBefore = activity.shouldShowRequestPermissionRationale(Manifest.permission.READ_CONTACTS)
                    contactsRequestedAt = SystemClock.elapsedRealtime()
                    ActivityCompat.requestPermissions(
                        activity,
                        arrayOf(Manifest.permission.READ_CONTACTS),
                        REQ_CONTACTS,
                    )
                    return@runOnUiThread
                }
                runContactsSync(starredToWhitelist)
            }
        }

        @JavascriptInterface
        fun setMobilePref(key: String, value: String) {
            val boolVal = value == "true" || value == "1"
            activity.runOnUiThread {
                performHaptic("toggle")
                when (key.trim()) {
                    "daily_sound" -> {
                        Prefs.setStandaloneDailySound(activity, boolVal)
                        if (Prefs.isAiCallEnabled(activity) && !PhoneModeManager.isSwitching()) {
                            startModeSwitch(Prefs.PHONE_MODE_AI)
                        }
                        if (Prefs.isAiCallEnabled(activity)) {
                            LocalAudioGuard(activity).applyHardMute()
                        }
                    }
                    "persistent_notif" -> {
                        Prefs.setStandalonePersistentNotif(activity, boolVal)
                        CallAudioService.refreshNotification(activity)
                    }
                    "summary_notif" -> {
                        // Same switch as the notify page's "Call summary" (summary.on); the old pref is only read once to carry it over.
                        NotifyPolicy.set(activity, "summary", "on", boolVal.toString())
                    }
                    "dnd_auto" -> {
                        if (boolVal && !DedicatedDndManager.hasPolicyAccess(activity)) {
                            launch(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))
                        } else {
                            Prefs.setStandaloneDndAutoAi(activity, boolVal)
                            if (boolVal) DedicatedDndManager.ensureRule(activity)
                        }
                    }
                    "dnd_any" -> {
                        Prefs.setStandaloneDndAnyMode(activity, boolVal)
                    }
                    "whitelist_action" -> {
                        val clean = Prefs.normalizeWhitelistAction(value)
                        Prefs.setStandaloneWhitelistAction(activity, clean)
                        EmbeddedAgent.patchSettings(
                            activity,
                            JSONObject().put("standalone_whitelist_action", clean).toString(),
                        )
                    }
                }
                pushNativeState()
            }
        }

        @JavascriptInterface
        fun syncTheme(theme: String) {
            activity.runOnUiThread {
                val dark = theme == "dark"
                applySystemBarTheme(dark)
                if (::webView.isInitialized) webView.setBackgroundColor(pageColor(dark))
                syncLook()
            }
        }

        /**
         * The page's theme choice ("light" | "dark" | "auto") and language code, pushed as soon as
         * it applies them. Written to [Prefs] at once; the localStorage read stays as a fallback.
         */
        @JavascriptInterface
        fun setLook(themeMode: String, lang: String) {
            activity.runOnUiThread {
                if (activity.isDestroyed) return@runOnUiThread
                Prefs.setAppThemeMode(activity, themeMode)
                val langChanged = Prefs.appLanguage(activity) != lang.trim().take(35)
                Prefs.setAppLanguage(activity, lang)
                AppLook.applySplashTheme(activity)
                if (langChanged) CallAudioService.relocalizeNotices(activity)
            }
        }

        /** True while the page has a screen to go back to; takes effect at once. */
        @JavascriptInterface
        fun setCanBack(can: Boolean) {
            activity.runOnUiThread {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && !backInProgress && !activity.isDestroyed) {
                    canBackPushed = true
                    setPageBackRegistered(can)
                }
            }
        }

        @JavascriptInterface
        fun haptic(kind: String) {
            activity.runOnUiThread { performHaptic(kind) }
        }

        @JavascriptInterface
        fun saveBase64File(base64: String, filename: String, mimeType: String) {
            val cleanName = filename.trim().ifEmpty { "bageo-export.bin" }.replace('/', '_')
            val cleanMime = mimeType.trim().ifEmpty { "application/octet-stream" }
            try {
                val bytes = Base64.decode(base64, Base64.DEFAULT)
                val dir = File(activity.cacheDir, "exports").apply { mkdirs() }
                val tmp = File.createTempFile("exp-", ".tmp", dir)
                tmp.writeBytes(bytes)
                activity.runOnUiThread {
                    launchCreateDocument(PendingExport(tmp, null, cleanName, cleanMime))
                }
            } catch (e: Exception) {
                Log.w(TAG, "saveBase64File failed: ${e.message}")
                activity.runOnUiThread {
                    Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show()
                }
            }
        }

        /**
         * A one-time download (a backup ticket): fetched from the agent right away, before the
         * owner picks where to save it (the ticket would run out meanwhile), and offered under
         * the name the agent gives it ([filename] when it gives none).
         */
        @JavascriptInterface
        fun downloadUrl(url: String, filename: String) {
            val fallback = filename.trim().ifEmpty { "bageo-backup" }.replace('/', '_')
            val target = resolveLocalUrl(url)
            if (target == null) {
                activity.runOnUiThread { Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show() }
                return
            }
            try {
                httpExecutor.execute { stageDownload(target, fallback) }
            } catch (e: Exception) {
                Log.w(TAG, "download not queued: ${e.message}")
                activity.runOnUiThread { Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show() }
            }
        }

        /**
         * A call recording: fetched a piece at a time into a cache file (a call of hours
         * would not fit in memory at once), then offered under [filename], the name the
         * page gives it.
         */
        @JavascriptInterface
        fun downloadRecording(url: String, filename: String) {
            val name = filename.trim().ifEmpty { "bageo-recording.wav" }.replace('/', '_')
            val target = resolveLocalUrl(url)
            if (target == null) {
                activity.runOnUiThread { Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show() }
                return
            }
            try {
                httpExecutor.execute { stageDownload(target, name, keepName = true) }
            } catch (e: Exception) {
                Log.w(TAG, "download not queued: ${e.message}")
                activity.runOnUiThread { Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show() }
            }
        }

        /**
         * Pick a backup file with the system picker and send it to the agent from here (no
         * base64 copy through the page). [headersJson]: the page's headers (its password).
         * The answer comes as `window.__bageoBackupPicked({status, body} | {error})`.
         */
        @JavascriptInterface
        fun importBackupFile(headersJson: String) {
            activity.runOnUiThread {
                pendingImportHeaders = headersJson
                val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                }
                if (!launch(pick, REQ_BACKUP_PICK)) {
                    pendingImportHeaders = null
                    backupPicked(JSONObject().put("error", "read_failed"))
                }
            }
        }

        /** A web address (calendar, update page) opened in the phone's browser. */
        @JavascriptInterface
        fun openExternal(url: String) {
            // Only Bageo's release pages and the web calendars; anything else is dropped quietly.
            val safe = ExternalLinkRules.allowed(url) ?: return
            activity.runOnUiThread { launch(Intent(Intent.ACTION_VIEW, Uri.parse(safe))) }
        }

        /** Current Android app version name (`BuildConfig.VERSION_NAME`). */
        @JavascriptInterface
        fun appVersion(): String = BuildConfig.VERSION_NAME

        @JavascriptInterface
        fun copyText(text: String) {
            activity.runOnUiThread { copyToClipboard(text) }
        }

        /**
         * Share plain text. [title] is the chooser label from the page (no new native string).
         * The page hears `window.__faqShareDone({ok}|{ok:false, code:"no_app"})`.
         */
        @JavascriptInterface
        fun shareText(text: String, title: String) {
            activity.runOnUiThread {
                val send = Intent(Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(Intent.EXTRA_TEXT, text)
                }
                val chooser = Intent.createChooser(send, title)
                val ok = launch(chooser)
                val code = if (ok) "ok" else FaqBridge.shareCode(0)
                val reply = JSONObject().put("ok", ok)
                if (!ok) reply.put("code", code)
                faqPage("__faqShareDone", reply)
            }
        }

        /**
         * Pick a plain-text file. [maxBytes] comes from the page. The page hears
         * `window.__faqPicked({text}|{error})` with `cancelled`, `too_large` or `not_text`.
         */
        @JavascriptInterface
        fun pickTextFile(maxBytes: Int) {
            activity.runOnUiThread {
                pendingFaqMax = maxBytes.coerceIn(1, FaqBridge.MAX_BYTES)
                val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "text/*"
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("text/plain", "text/markdown", "text/*"))
                }
                if (!launch(pick, REQ_FAQ_PICK)) {
                    pendingFaqMax = null
                    faqPage("__faqPicked", JSONObject().put("error", "cancelled"))
                }
            }
        }

        /**
         * Change the app's icon on the home screen to [id] (a key of [APP_ICONS]):
         * "ok" once the system has the new icon on, "in_call" (not during a call),
         * "bad" (no such icon) or "failed" (the system did not switch it; nothing changed).
         */
        @JavascriptInterface
        fun setAppIcon(id: String): String {
            val clean = id.trim()
            if (clean !in APP_ICONS) return "bad"
            if (!PhoneModeManager.isPhoneIdle(activity)) return "in_call"
            if (activity.isDestroyed || !applyAppIcon(clean)) return "failed"
            activity.runOnUiThread {
                if (activity.isDestroyed) return@runOnUiThread
                performHaptic("confirm")
                pushNativeState()
            }
            return "ok"
        }
    }

    // ---------------------------------------------------------------- Old update notice

    /** Removes the update notice, its channels and its memory left by older versions. */
    private fun clearOldUpdateNotice(ctx: Context) {
        try {
            val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
            nm.cancel(OLD_NOTIF_UPDATE_ID)
            for (id in OLD_UPDATE_CHANNEL_IDS) nm.deleteNotificationChannel(id)
            ctx.applicationContext.createDeviceProtectedStorageContext()
                .deleteSharedPreferences(OLD_UPDATE_NOTICE_PREFS)
        } catch (e: Exception) {
            Log.w(TAG, "old update notice cleanup failed: ${e.message}")
        }
    }

    // ---------------------------------------------------------------- App icon

    private fun iconPrefs() = activity.getSharedPreferences(ICON_PREFS, Context.MODE_PRIVATE)

    private fun iconComponent(id: String): ComponentName =
        ComponentName(activity.packageName, "${MainActivity::class.java.`package`?.name ?: activity.packageName}.${APP_ICONS.getValue(id)}")

    /** The icon picked last, else the one switched on (an install starts with the original). */
    private fun currentAppIcon(): String {
        iconPrefs().getString(KEY_APP_ICON, null)?.takeIf { it in APP_ICONS }?.let { return it }
        val pm = activity.packageManager
        for (id in APP_ICONS.keys) {
            if (id == ICON_DEFAULT) continue
            val state = try {
                pm.getComponentEnabledSetting(iconComponent(id))
            } catch (_: Exception) {
                PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
            }
            if (state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED) return id
        }
        return ICON_DEFAULT
    }

    private fun setIconEntry(id: String, on: Boolean): Boolean = try {
        activity.packageManager.setComponentEnabledSetting(
            iconComponent(id),
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
        true
    } catch (e: Exception) {
        Log.w(TAG, "app icon $id: ${e.message}")
        false
    }

    /** Whether the system has the icon entry [id] on (the original is on until switched off). */
    private fun iconEntryOn(id: String): Boolean {
        val state = try {
            activity.packageManager.getComponentEnabledSetting(iconComponent(id))
        } catch (_: Exception) {
            return false
        }
        return state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED ||
            (state == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT && id == ICON_DEFAULT)
    }

    /**
     * The new icon's entry goes on first, so the app is never without one; the others go off.
     * The entry this screen was opened from stays on until the app leaves the screen
     * ([finishAppIconSwitch]): switching it off now could close the app.
     * True once the system shows the new entry on and the others off; otherwise the entries
     * go back to how they were and the pick is not kept.
     */
    private fun applyAppIcon(id: String): Boolean {
        val before = APP_ICONS.keys.filter { iconEntryOn(it) }.ifEmpty { listOf(ICON_DEFAULT) }
        val openedFrom = activity.componentName
        val switched = setIconEntry(id, true) && iconEntryOn(id) &&
            APP_ICONS.keys
                .filter { it != id && iconComponent(it) != openedFrom }
                .all { other -> setIconEntry(other, false) && !iconEntryOn(other) }
        if (!switched) {
            Log.w(TAG, "app icon $id: not switched, back to ${before.joinToString()}")
            for (other in before) setIconEntry(other, true)
            for (other in APP_ICONS.keys) if (other !in before) setIconEntry(other, false)
            return false
        }
        iconPrefs().edit().putString(KEY_APP_ICON, id).apply()
        AppLook.applySplashTheme(activity)
        // The ongoing notification takes its tint from the pick: post it again now.
        CallAudioService.refreshNotification(activity)
        return true
    }

    /** Switch off every icon entry but the one picked (when the app leaves the screen). */
    private fun finishAppIconSwitch() {
        val picked = iconPrefs().getString(KEY_APP_ICON, null)?.takeIf { it in APP_ICONS } ?: return
        val pm = activity.packageManager
        for (other in APP_ICONS.keys) {
            if (other == picked) continue
            val state = try {
                pm.getComponentEnabledSetting(iconComponent(other))
            } catch (_: Exception) {
                continue
            }
            val on = state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED ||
                (state == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT && other == ICON_DEFAULT)
            if (on) setIconEntry(other, false)
        }
    }

    /** One request from the page's JS bridge; the reply as JSON for `__bageoHttpDone`. */
    private fun runPageRequest(method: String, url: String, headersJson: String, bodyBase64: String): JSONObject {
        val reply = JSONObject()
        try {
            val target = consoleTarget(Uri.parse(url.trim()))
            if (target == null) {
                reply.put("status", 0)
                return reply
            }
            val headers = LinkedHashMap<String, String>()
            val given = try {
                JSONObject(headersJson)
            } catch (_: Exception) {
                JSONObject()
            }
            for (key in given.keys()) headers[key] = given.optString(key)
            val body = if (bodyBase64.isEmpty()) null else Base64.decode(bodyBase64, Base64.DEFAULT)
            val verb = method.trim().uppercase().ifEmpty { "GET" }
            val res = EmbeddedAgent.http(verb, target, headers, body)
            // A saved or restored setting may have switched text forwarding off.
            if (verb != "GET") SmsForward.resume(activity)
            if (res == null) {
                reply.put("status", 0)
                return reply
            }
            val outHeaders = JSONObject()
            for ((name, value) in res.headers) {
                if (!outHeaders.has(name)) outHeaders.put(name, value)
            }
            reply.put("status", res.status)
                .put("headers", outHeaders)
                .put("body", Base64.encodeToString(res.body, Base64.NO_WRAP))
        } catch (t: Throwable) {
            Log.w(TAG, "console request failed: ${t.message}")
            reply.put("status", 0)
        }
        return reply
    }

    private fun openDialerOrPhoneApp(number: String) {
        val clean = number.trim()
        if (!Prefs.isAiCallEnabled(activity)) {
            if (PhoneModeManager.openSystemPhoneApp(activity, clean)) {
                return
            }
        }
        val intent = Intent(activity, OwnerCallActivity::class.java)
            .putExtra("mode", OwnerCallActivity.MODE_DIALER)
        if (clean.isNotEmpty()) intent.putExtra("dial_number", clean)
        launch(intent)
    }

    private fun runContactsSync(starredToWhitelist: Boolean) {
        Thread({
            val res = PhoneContactsSync.syncNow(activity, starredToWhitelist)
            activity.runOnUiThread {
                if (activity.isDestroyed) return@runOnUiThread
                pushContactsSyncResult(res)
                pushNativeState()
            }
        }, "bageo-contacts-sync").start()
    }

    private fun startModeSwitch(target: String): Boolean {
        val waiting = PhoneModeManager.requestSwitchAfterBoot(
            activity,
            target,
            callBusy = !PhoneModeManager.isPhoneIdle(activity),
        ) { result ->
            activity.runOnUiThread {
                if (activity.isDestroyed) return@runOnUiThread
                if (result.ok && result.mode == Prefs.PHONE_MODE_AI && hasRequiredPerms()) {
                    val settled = DialerRoleHelper.ensureRoles(activity)
                    CallAudioService.ensureArmed(activity)
                    if (!settled && PhoneModeManager.withinBootWindow()) {
                        PhoneModeManager.watchDialerAfterBoot(activity) {
                            activity.runOnUiThread {
                                if (!activity.isDestroyed) pushNativeState()
                            }
                        }
                    }
                }
                pushNativeState()
                refreshSoon()
            }
        }
        activity.runOnUiThread { if (!activity.isDestroyed) pushNativeState() }
        return waiting
    }

    private fun ringIsOn(): Boolean = try {
        (activity.getSystemService(AudioManager::class.java)?.getStreamVolume(AudioManager.STREAM_RING) ?: 0) > 0
    } catch (_: Exception) {
        false
    }

    // ---------------------------------------------------------------- Exports & File Picker

    private fun startUrlExport(rawUrl: String, filename: String, mimeType: String) {
        val resolved = resolveLocalUrl(rawUrl)
        if (resolved == null) {
            Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show()
            return
        }
        launchCreateDocument(
            PendingExport(null, resolved, filename, mimeType.ifBlank { "application/octet-stream" }),
        )
    }

    private fun resolveLocalUrl(rawUrl: String): String? {
        val raw = rawUrl.trim()
        if (raw.isEmpty()) return null
        return try {
            val resolved = java.net.URI("$CONSOLE_ORIGIN/calls/").resolve(raw)
            consoleTarget(Uri.parse(resolved.toString()))
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Fetch [target] into a cache file now (background thread), then ask where to save it.
     * [keepName]: offer it as [fallbackName] even when the agent names it.
     */
    private fun stageDownload(target: String, fallbackName: String, keepName: Boolean = false) {
        var staged: File? = null
        var name = fallbackName
        var mime = "application/octet-stream"
        try {
            val dir = File(activity.cacheDir, "exports").apply { mkdirs() }
            val file = File.createTempFile("dl-", ".tmp", dir)
            staged = file
            val res = fetchInPieces(target, file)
            if (res != null && res.ok) {
                if (!keepName) name = attachmentName(res.header("content-disposition")) ?: fallbackName
                mime = res.header("content-type")?.substringBefore(';')?.trim()?.ifEmpty { null } ?: mime
            } else {
                Log.w(TAG, "download answered ${res?.status}")
                file.delete()
                staged = null
            }
        } catch (e: Exception) {
            Log.w(TAG, "download failed: ${e.message}")
            staged?.delete()
            staged = null
        }
        val file = staged
        activity.runOnUiThread {
            if (activity.isDestroyed) {
                file?.delete()
            } else if (file == null) {
                Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show()
            } else {
                launchCreateDocument(PendingExport(file, null, name, mime))
            }
        }
    }

    /**
     * [target] into [file]: a piece of [PIECE_BYTES] at a time while the agent answers in
     * pieces (206, recordings), or whole when it answers whole (200). The first answer
     * (its status and headers), or null when no piece came or the pieces did not join up.
     */
    private fun fetchInPieces(target: String, file: File): EmbeddedAgent.HttpResult? {
        return file.outputStream().use { out ->
            var first: EmbeddedAgent.HttpResult? = null
            var from = 0L
            var total = Long.MAX_VALUE
            while (from < total) {
                val res = EmbeddedAgent.http("GET", target, mapOf("Range" to "bytes=$from-${from + PIECE_BYTES - 1}"))
                    ?: return null
                if (first == null) first = res
                if (res.status != 206) {
                    if (from != 0L) return null
                    if (res.ok) out.write(res.body)
                    return res
                }
                val m = CONTENT_RANGE_RE.find(res.header("content-range").orEmpty()) ?: return null
                val start = m.groupValues[1].toLong()
                val end = m.groupValues[2].toLong()
                if (start != from || end < start || res.body.size.toLong() != end - start + 1) return null
                out.write(res.body)
                total = m.groupValues[3].toLong()
                from = end + 1
            }
            first
        }
    }

    /** The file name of a `Content-Disposition` header (`filename*=UTF-8''…` or `filename="…"`). */
    private fun attachmentName(disposition: String?): String? {
        if (disposition.isNullOrBlank()) return null
        val encoded = STAR_NAME_RE.find(disposition)?.groupValues?.get(1)?.trim()
        val raw = encoded?.let {
            try {
                URLDecoder.decode(it.replace("+", "%2B"), "UTF-8")
            } catch (_: Exception) {
                null
            }
        } ?: PLAIN_NAME_RE.find(disposition)?.groupValues?.get(1)
        return raw?.trim()?.replace('/', '_')?.replace('\\', '_')?.ifEmpty { null }
    }

    /** Hand the result of a backup import to the page. */
    private fun backupPicked(reply: JSONObject) {
        val js = "if(window.__bageoBackupPicked)window.__bageoBackupPicked($reply);"
        activity.runOnUiThread {
            if (!activity.isDestroyed && ::webView.isInitialized) webView.evaluateJavascript(js, null)
        }
    }

    /** Hand a share or file-pick result to a page function. The name is one of ours, not file text. */
    private fun faqPage(fn: String, payload: JSONObject) {
        val js = "if(window.$fn)window.$fn($payload);"
        activity.runOnUiThread {
            if (!activity.isDestroyed && ::webView.isInitialized) webView.evaluateJavascript(js, null)
        }
    }

    /** Read a picked text file, or a code the page already has words for. */
    private fun readPickedText(uri: Uri, maxBytes: Int): JSONObject {
        var name = ""
        var size = -1L
        try {
            activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val ni = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    val si = c.getColumnIndex(OpenableColumns.SIZE)
                    if (ni >= 0 && !c.isNull(ni)) name = c.getString(ni).orEmpty()
                    if (si >= 0 && !c.isNull(si)) size = c.getLong(si)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "text file details: ${e.javaClass.simpleName}")
        }
        val mime = try { activity.contentResolver.getType(uri) } catch (_: Exception) { null }
        val early = FaqBridge.pickCode(false, size, maxBytes, mime, name, false)
        if (early != null) return JSONObject().put("error", early)
        val bytes = try {
            activity.contentResolver.openInputStream(uri)?.use { readCapped(it, size, maxBytes.toLong()) }
                ?: return JSONObject().put("error", "not_text")
        } catch (_: TooLargeException) {
            return JSONObject().put("error", "too_large")
        } catch (e: Exception) {
            Log.w(TAG, "text file read failed: ${e.javaClass.simpleName}")
            return JSONObject().put("error", "not_text")
        }
        val late = FaqBridge.pickCode(false, bytes.size.toLong(), maxBytes, mime, name, FaqBridge.hasNul(bytes))
        if (late != null) return JSONObject().put("error", late)
        return JSONObject().put("text", String(bytes, Charsets.UTF_8))
    }

    /**
     * Read the picked backup (at most [IMPORT_MAX_BYTES], the agent's limit) and send it to the
     * agent's import (background thread): `{status, body}` with the agent's answer, or
     * `{error}`: `too_large`, `read_failed`, `no_answer`.
     */
    private fun importBackup(uri: Uri, headersJson: String): JSONObject {
        val reply = JSONObject()
        var name = "backup"
        var size = -1L
        try {
            activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val ni = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    val si = c.getColumnIndex(OpenableColumns.SIZE)
                    if (ni >= 0 && !c.isNull(ni)) name = c.getString(ni).orEmpty().ifBlank { name }
                    if (si >= 0 && !c.isNull(si)) size = c.getLong(si)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "backup file details: ${e.message}")
        }
        if (size > IMPORT_MAX_BYTES) return reply.put("error", "too_large")
        val body: ByteArray = try {
            activity.contentResolver.openInputStream(uri)?.use { readCapped(it, size, IMPORT_MAX_BYTES) }
                ?: return reply.put("error", "read_failed")
        } catch (_: TooLargeException) {
            return reply.put("error", "too_large")
        } catch (_: OutOfMemoryError) {
            return reply.put("error", "too_large")
        } catch (e: Exception) {
            Log.w(TAG, "backup file read failed: ${e.message}")
            return reply.put("error", "read_failed")
        }
        val headers = LinkedHashMap<String, String>()
        try {
            val given = JSONObject(headersJson)
            for (key in given.keys()) headers[key] = given.optString(key)
        } catch (_: Exception) {
        }
        headers["content-type"] = activity.contentResolver.getType(uri) ?: "application/octet-stream"
        headers["x-filename"] = URLEncoder.encode(name, "UTF-8").replace("+", "%20")
        var res: EmbeddedAgent.HttpResult? = null
        try {
            res = EmbeddedAgent.http("POST", "/calls/api/backup/import", headers, body)
        } catch (_: OutOfMemoryError) {
            return reply.put("error", "too_large")
        }
        val answer = res ?: return reply.put("error", "no_answer")
        SmsForward.resume(activity)
        return reply.put("status", answer.status).put("body", String(answer.body, Charsets.UTF_8))
    }

    private class TooLargeException : IOException("larger than the import limit")

    /** All of [input], at most [max] bytes ([TooLargeException] past that). */
    private fun readCapped(input: InputStream, knownSize: Long, max: Long): ByteArray {
        if (knownSize in 0..max) {
            val bytes = ByteArray(knownSize.toInt())
            var off = 0
            while (off < bytes.size) {
                val n = input.read(bytes, off, bytes.size - off)
                if (n < 0) break
                off += n
            }
            if (off < bytes.size) return bytes.copyOf(off)
            if (input.read() < 0) return bytes
            throw IOException("the file grew while it was read")
        }
        val out = ByteArrayOutputStream(64 * 1024)
        val buf = ByteArray(64 * 1024)
        var total = 0L
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > max) throw TooLargeException()
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }

    private fun launchCreateDocument(job: PendingExport) {
        pendingExport?.stagedFile?.delete()
        pendingExport = job
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = job.mimeType
            putExtra(Intent.EXTRA_TITLE, job.filename)
        }
        if (!launch(intent, REQ_CREATE_DOC)) {
            job.stagedFile?.delete()
            pendingExport = null
            Toast.makeText(activity, R.string.sa_save_fail, Toast.LENGTH_SHORT).show()
        }
    }

    private fun finishPendingExport(job: PendingExport, destUri: Uri) {
        Thread({
            var ok = false
            try {
                activity.contentResolver.openOutputStream(destUri)?.use { out ->
                    if (job.stagedFile != null) {
                        job.stagedFile.inputStream().use { input -> input.copyTo(out) }
                        ok = true
                    } else if (job.downloadTarget != null) {
                        val res = EmbeddedAgent.http("GET", job.downloadTarget)
                        if (res != null && res.ok) {
                            out.write(res.body)
                            ok = true
                        }
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "export copy failed: ${e.message}")
            } finally {
                job.stagedFile?.delete()
            }
            activity.runOnUiThread {
                Toast.makeText(
                    activity,
                    if (ok) R.string.sa_save_ok else R.string.sa_save_fail,
                    Toast.LENGTH_SHORT,
                ).show()
            }
        }, "bageo-export").start()
    }

    private fun parseChooserResult(resultCode: Int, data: Intent?): Array<Uri>? {
        if (resultCode != Activity.RESULT_OK || data == null) return null
        val single = data.data
        if (single != null) return arrayOf(single)
        val clip = data.clipData
        if (clip != null && clip.itemCount > 0) {
            return Array(clip.itemCount) { idx -> clip.getItemAt(idx).uri }
        }
        return WebChromeClient.FileChooserParams.parseResult(resultCode, data)
    }

    // ---------------------------------------------------------------- Permissions, System Bars & Helpers

    private fun handleLaunchIntent(intent: Intent?) {
        val openCall = intent?.getStringExtra("open_call_id")?.trim()?.takeIf { it.isNotBlank() }
        val openTab = intent?.getStringExtra("open_tab")?.trim()?.takeIf { it.isNotBlank() && it.length <= 32 }
        val openItem = intent?.getStringExtra("open_item").orEmpty()
        val openQuestion = intent?.getStringExtra("open_question").orEmpty()
        intent?.removeExtra("open_tab")
        intent?.removeExtra("open_item")
        intent?.removeExtra("open_question")
        openCall?.let { callId ->
            pendingOpenCallId = callId
            checkEmbeddedReady()
        }
        // A call's page wins over a tab (a notice names one of them only).
        if (openCall == null && openTab != null) {
            pendingOpenTab = openTab
            pendingOpenItem = openItem
            pendingOpenQuestion = openQuestion
            openPendingTab()
        }
        if (launchServiceAction(intent?.action) != null && hasRequiredPerms()) CallAudioService.ensureArmed(activity)
    }

    private fun hasRequiredPerms(): Boolean = requiredPermissions().all { isGranted(it) }

    private fun requiredPermissions(): List<String> {
        val need = mutableListOf(
            Manifest.permission.RECORD_AUDIO,
            Manifest.permission.READ_PHONE_STATE,
            Manifest.permission.ANSWER_PHONE_CALLS,
        )
        if (Build.VERSION.SDK_INT >= 33) {
            need += Manifest.permission.POST_NOTIFICATIONS
        }
        return need
    }

    private fun requestMissingRuntimePermissions() {
        val missing = runtimePermissions.filter { !isGranted(it) }
        if (missing.isEmpty()) {
            pushNativeState()
            return
        }
        grantRationaleBefore = missing.associateWith { activity.shouldShowRequestPermissionRationale(it) }
        grantRequestedAt = SystemClock.elapsedRealtime()
        ActivityCompat.requestPermissions(activity, missing.toTypedArray(), REQ_GRANT_ALL)
    }

    /** Sending texts (the reply to a caller's booking) or receiving them (forwarding); settings when it was turned down for good. */
    private fun requestSmsPermission(perm: String = Manifest.permission.SEND_SMS) {
        if (isGranted(perm)) {
            pushNativeState()
            return
        }
        grantRationaleBefore = mapOf(perm to activity.shouldShowRequestPermissionRationale(perm))
        grantRequestedAt = SystemClock.elapsedRealtime()
        ActivityCompat.requestPermissions(activity, arrayOf(perm), REQ_GRANT_ALL)
    }

    private fun requestScreeningRole() {
        val rm = activity.getSystemService(RoleManager::class.java) ?: return
        if (!rm.isRoleAvailable(RoleManager.ROLE_CALL_SCREENING) ||
            rm.isRoleHeld(RoleManager.ROLE_CALL_SCREENING)
        ) {
            pushNativeState()
            return
        }
        try {
            activity.startActivityForResult(
                rm.createRequestRoleIntent(RoleManager.ROLE_CALL_SCREENING),
                REQ_SCREENING_ROLE,
            )
        } catch (e: Exception) {
            Log.w(TAG, "ROLE_CALL_SCREENING failed: ${e.message}")
        }
    }

    private fun requestBatteryExemption() {
        val ok = launch(
            Intent(
                Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                Uri.parse("package:${activity.packageName}"),
            ),
        )
        if (!ok) launch(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
    }

    private fun copyToClipboard(text: String) {
        val cm = activity.getSystemService(ClipboardManager::class.java) ?: return
        cm.setPrimaryClip(ClipData.newPlainText("Bageo", text))
    }

    private fun launch(intent: Intent, reqCode: Int? = null): Boolean = try {
        if (reqCode != null) {
            activity.startActivityForResult(intent, reqCode)
        } else {
            activity.startActivity(intent)
        }
        true
    } catch (e: Exception) {
        Log.w(TAG, "launch ${intent.action} failed: ${e.message}")
        false
    }

    private fun refreshSoon() {
        handler.postDelayed({ if (!activity.isDestroyed) pushNativeState() }, 650L)
    }

    private fun isGranted(perm: String): Boolean =
        ContextCompat.checkSelfPermission(activity, perm) == PackageManager.PERMISSION_GRANTED

    private fun isServiceRunning(): Boolean = try {
        val am = activity.getSystemService(ActivityManager::class.java)
        @Suppress("DEPRECATION")
        am?.getRunningServices(Int.MAX_VALUE)
            ?.any { it.service.className == CallAudioService::class.java.name } == true
    } catch (_: Exception) {
        false
    }

    private fun deviceName(): String {
        val m = Build.MANUFACTURER.orEmpty().trim()
        val model = Build.MODEL.orEmpty().trim()
        return if (m.isEmpty() || model.startsWith(m, ignoreCase = true)) model else "$m $model"
    }

    private fun deviceSerial(): String {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Build.getSerial()
            } else {
                @Suppress("DEPRECATION")
                Build.SERIAL
            }
        } catch (_: SecurityException) {
            "pixel-${Process.myUid()}"
        }.ifBlank { "pixel-${Process.myUid()}" }
    }

    private fun performHaptic(kind: String) {
        val view = if (::webView.isInitialized) webView else rootView
        val code = when (kind) {
            "confirm" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
            "reject" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
            "toggle" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) HapticFeedbackConstants.TOGGLE_ON else HapticFeedbackConstants.CLOCK_TICK
            else -> HapticFeedbackConstants.KEYBOARD_TAP
        }
        try {
            view.performHapticFeedback(code)
        } catch (_: Exception) {
        }
    }

    /** The page's own two colours (white, black) for the window round it and the system bars. */
    private fun pageColor(dark: Boolean): Int = themeBridge.pageColor(dark)

    private fun navColor(dark: Boolean): Int = themeBridge.navColor(dark)

    private fun syncSystemBarsWithSystemNightMode() {
        applySystemBarTheme(isSystemNight())
    }

    private fun isSystemNight(): Boolean =
        (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES

    @Suppress("DEPRECATION")
    private fun applySystemBarTheme(isDark: Boolean) {
        val bgColor = pageColor(isDark)
        val navColor = navColor(isDark)
        if (::rootView.isInitialized) rootView.setBackgroundColor(bgColor)
        try {
            activity.window.statusBarColor = bgColor
            activity.window.navigationBarColor = navColor
            val ctrl = WindowCompat.getInsetsController(activity.window, rootView)
            ctrl.isAppearanceLightStatusBars = !isDark
            ctrl.isAppearanceLightNavigationBars = !isDark
            // Gesture and button bars stay clear (the page colour shows through) instead of a grey scrim.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                activity.window.isNavigationBarContrastEnforced = false
            }
        } catch (_: Exception) {
        }
    }

    /**
     * Hands the page the system bar heights (CSS px) as --bageo-inset-top/-bottom/-left/-right: a WebView
     * answers env(safe-area-inset-*) with the display cutout only, so the page prefers these.
     * Sent on every insets change and again once the page has loaded.
     */
    /**
     * Copies the page's theme choice (pca.theme_mode) and language (pca.lang, else the language
     * the server chose) into [Prefs], so the call screens and the next start's splash screen
     * look like the app. The page is the owner of both; this only reads them.
     */
    private fun syncLook() {
        if (!::webView.isInitialized) return
        val js = "(function(){try{return (localStorage.getItem('pca.theme_mode')||'auto')+'|'+" +
            "(localStorage.getItem('pca.lang')||localStorage.getItem('pca.srvlang')||'')}catch(e){return ''}})()"
        webView.evaluateJavascript(js) { raw ->
            val s = raw?.trim('"').orEmpty()
            if (!s.contains('|')) return@evaluateJavascript
            val mode = s.substringBefore('|')
            val lang = s.substringAfter('|')
            val langChanged = Prefs.appLanguage(activity) != lang.trim().take(35)
            Prefs.setAppThemeMode(activity, mode)
            Prefs.setAppLanguage(activity, lang)
            AppLook.applySplashTheme(activity)
            if (langChanged) CallAudioService.relocalizeNotices(activity)
        }
    }

    private fun injectInsets() {
        val bars = lastBars ?: return
        if (!::webView.isInitialized) return
        val d = activity.resources.displayMetrics.density
        fun px(v: Int) = "${v / d}px"
        val js = "(function(){var s=document.documentElement.style;" +
            "s.setProperty('--bageo-inset-top','${px(bars.top)}');" +
            "s.setProperty('--bageo-inset-bottom','${px(bars.bottom)}');" +
            "s.setProperty('--bageo-inset-left','${px(bars.left)}');" +
            "s.setProperty('--bageo-inset-right','${px(bars.right)}');})()"
        webView.evaluateJavascript(js, null)
    }

    private fun applySystemBarInsets(root: View) {
        WindowCompat.setDecorFitsSystemWindows(activity.window, false)
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout(),
            )
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            // The page draws under the status bar and the gesture bar itself
            // (env(safe-area-inset-top / -bottom)), like the system apps: its header
            // and tab bar run to the screen edges and a sheet's dimming covers the
            // status bar too. Padding here as well left empty strips. Only the
            // keyboard pushes the page up. The sides (landscape bars and cutout) go to
            // the page as --bageo-inset-left/-right too.
            // The keyboard covers the gesture bar too (its inset includes it), so the page is lifted
            // by the whole keyboard and its bottom inset is 0 meanwhile: the bar is not counted twice.
            val keyboardUp = insets.isVisible(WindowInsetsCompat.Type.ime()) && ime.bottom > 0
            if (keyboardUp != lastImeUp) {
                lastImeUp = keyboardUp
                if (::webView.isInitialized) {
                    webView.evaluateJavascript("window.__onBageoIme && window.__onBageoIme($keyboardUp)", null)
                }
            }
            lastBars = androidx.core.graphics.Insets.of(bars.left, bars.top, bars.right, if (keyboardUp) 0 else bars.bottom)
            injectInsets()
            view.setPadding(0, 0, 0, if (keyboardUp) ime.bottom else 0)
            insets
        }
    }

    companion object {
        const val ENABLED = true

        /** The app's language and theme on a screen's base context (see [AppLook]). */
        fun wrapContext(base: Context): Context = AppLook.wrap(base)
        private const val TAG = "StandaloneUi"

        /**
         * Where the page lives: Android's reserved address for app content, which never
         * reaches the network. Every request for it is answered inside this app.
         */
        private const val CONSOLE_HOST = "appassets.androidplatform.net"
        private const val CONSOLE_ORIGIN = "https://$CONSOLE_HOST"
        private const val CONSOLE_URL = "$CONSOLE_ORIGIN/calls/mobile"
        private const val MAX_REDIRECTS = 3
        private const val RESTART_EVERY_MS = 5_000L
        private val CHARSET_RE = Regex("charset=([^;]+)", RegexOption.IGNORE_CASE)
        private val STAR_NAME_RE = Regex("filename\\*\\s*=\\s*UTF-8''([^;]+)", RegexOption.IGNORE_CASE)
        private val PLAIN_NAME_RE = Regex("filename\\s*=\\s*\"?([^\";]+)\"?", RegexOption.IGNORE_CASE)
        private val CONTENT_RANGE_RE = Regex("bytes\\s+(\\d+)-(\\d+)/(\\d+)", RegexOption.IGNORE_CASE)

        /** A download's piece (the agent's own limit, embedded.rs LOCAL_AUDIO_SLICE). */
        private const val PIECE_BYTES = 4L * 1024 * 1024

        /** The agent's largest backup import (backup.rs IMPORT_MAX_BYTES). */
        private const val IMPORT_MAX_BYTES = 200L * 1024 * 1024

        /** Set from the parameters of WebResourceResponse, or not for a web view. */
        private val SKIPPED_RESPONSE_HEADERS = setOf("content-type", "content-encoding", "transfer-encoding", "connection")

        private const val REQ_GRANT_ALL = 101
        private const val REQ_CONTACTS = 102
        private const val REQ_CALENDAR = 103
        private const val CALENDAR_CHANGE_MS = 800L
        private const val REQ_SCREENING_ROLE = 7102
        private const val REQ_FILE_CHOOSER = 7103
        private const val REQ_CREATE_DOC = 7104
        private const val REQ_BACKUP_PICK = 7105
        private const val REQ_FAQ_PICK = 7106
        private const val POLL_READY_MS = 200L
        private const val TICK_MS = 2_500L
        private const val INSTANT_DENIAL_MS = 350L

        /** The app icons the owner can pick: id (as the page names it) to its launcher alias. */
        private val APP_ICONS = linkedMapOf(
            "default" to "LauncherDefault",
            "white" to "LauncherWhite",
            "black" to "LauncherBlack",
            "line" to "LauncherLine",
            "blue" to "LauncherBlue",
            "theme" to "LauncherTheme",
        )
        private const val ICON_DEFAULT = "default"
        private const val ICON_PREFS = "standalone_ui"
        private const val KEY_APP_ICON = "app_icon"

        // Older versions posted update notices here; updates now show only inside the app.
        private val OLD_UPDATE_CHANNEL_IDS = listOf("bageo_updates", "bageo_update_available")
        private const val OLD_NOTIF_UPDATE_ID = 49
        private const val OLD_UPDATE_NOTICE_PREFS = "bageo_update_notice"
    }
}

/** Share and text-file decisions for the question book. Codes only; the page has the words. */
internal object FaqBridge {
    const val MAX_BYTES = 512 * 1024

    fun shareCode(resolved: Int): String = if (resolved > 0) "ok" else "no_app"

    fun hasNul(bytes: ByteArray): Boolean = bytes.any { it == 0.toByte() }

    fun allowsText(mime: String?, name: String?): Boolean {
        val type = mime?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        val ext = name?.substringAfterLast('.', "")?.lowercase().orEmpty()
        if (type.startsWith("text/")) return true
        if (ext == "txt" || ext == "md" || ext == "text" || ext == "markdown") return true
        if (type.isEmpty() || type == "application/octet-stream") return true
        return false
    }

    /** Null when the file can be read as text. */
    fun pickCode(cancelled: Boolean, size: Long, maxBytes: Int, mime: String?, name: String?, hasNul: Boolean): String? {
        if (cancelled) return "cancelled"
        if (size > maxBytes) return "too_large"
        if (!allowsText(mime, name) || hasNul) return "not_text"
        return null
    }
}
