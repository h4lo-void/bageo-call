// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.io.File

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.pm.ServiceInfo
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Process
import android.os.PowerManager
import android.os.SystemClock
import android.telecom.TelecomManager
import android.telephony.PhoneStateListener
import android.telephony.SubscriptionManager
import android.telephony.TelephonyCallback
import android.telephony.TelephonyManager
import android.util.Log
import androidx.core.app.NotificationCompat
import com.pixelcallai.streamer.live.FloatEventCard
import com.pixelcallai.streamer.live.FloatEvents
import com.pixelcallai.streamer.live.HeadsUp
import com.pixelcallai.streamer.live.LiveAlert
import com.pixelcallai.streamer.live.LiveCallHub
import com.pixelcallai.streamer.live.LiveCallRoute
import com.pixelcallai.streamer.live.LiveIntents
import com.pixelcallai.streamer.live.LiveNoticeText
import com.pixelcallai.streamer.live.LivePhase
import com.pixelcallai.streamer.live.LiveState
import com.pixelcallai.streamer.live.LiveText
import com.pixelcallai.streamer.live.LiveUpdateEnhancers
import com.pixelcallai.streamer.live.LocalNotices
import com.pixelcallai.streamer.live.NotificationEnhancers
import com.pixelcallai.streamer.live.NotifyEvent
import com.pixelcallai.streamer.live.NotifyPolicy
import com.pixelcallai.streamer.live.NotifyRules
import com.pixelcallai.streamer.live.NotifySettingsStore
import com.pixelcallai.streamer.live.SurfaceKind
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.Executors
import java.util.concurrent.Future

/**
 * Background watcher + silent AI call handler.
 * - Normal phone mode ([Prefs.phoneMode] = normal): only the CONTROL_IDLE connection
 *   (status + remote mode switch). No muting, no roles, no answering.
 * - Idle/armed: CONTROL_IDLE WebSocket to the agent; hard-mute local mic/speaker.
 * - RINGING: wait until the agent control path is up, report `incoming`, ring for the
 *   agent's `answer_plan` (~one ring; the agent warms up the AI session meanwhile),
 *   then answer (or decline when the plan says `reject`). Agent not up in time: the call
 *   is not answered and keeps ringing (carrier missed call / voicemail).
 * - OFFHOOK: TYPE_TELEPHONY inject + media BridgeClient; the agent decides what the
 *   caller hears (AI voice). No phone-local menu (LOCAL_MENU_ENABLED=false).
 *   A call dialed by hand on the phone gets no AI and is not muted. If the media
 *   connection drops and is not back within [MEDIA_LOST_HANGUP_MS], the call is ended.
 */
class CallAudioService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var captureJob: Job? = null
    private var sessionJob: Job? = null
    private var bridge: BridgeClient? = null
    @Volatile private var controlClient: AgentControlClient? = null
    /** Agent `send_sms`; answers on the control connection. */
    private var smsSender: SmsSender? = null
    private var injector: UplinkInjector? = null
    private var audioGuard: LocalAudioGuard? = null
    private var wakeController: CallWakeController? = null
    /**
     * AudioTrack teardown can block inside AudioFlinger even after stop/interrupt.
     * Keep it off the service main thread and serialize it with the next start.
     */
    private val injectorStopExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "telephony-injector-stop").apply { isDaemon = true }
    }
    @Volatile private var injectorStopFuture: Future<*>? = null
    /** Agent callback ids from `place_call` (cleared on session end). */
    private var pendingOutboundCallId: String? = null
    private var pendingOutboundNumber: String? = null
    private var pendingOutboundTaskId: String? = null
    /** The `place_call` reached DIALING/OFFHOOK; one that never does is dropped after 30 s. */
    @Volatile private var pendingOutboundDialed = false
    private var pendingOutboundExpiry: Runnable? = null
    /** What the next media hello says this session is. Set before [startCallSession]. */
    private var helloDirection: String = BridgeClient.HELLO_DIRECTION_INCOMING
    private var helloCallId: String = ""
    private var telephonyManager: TelephonyManager? = null
    private var telephonyCallback: TelephonyCallback? = null
    @Suppress("DEPRECATION")
    private var legacyListener: PhoneStateListener? = null
    @Volatile private var callActive = false
    /** Invalidates every callback/job owned by the previous media session. */
    private val sessionGeneration = AtomicLong(0)
    /** Prevents a delayed async restore from stopping a newly re-armed service. */
    private val stopRequestSequence = AtomicLong(0)
    private val mainHandler = Handler(Looper.getMainLooper())
    private var pendingServiceStopToken = NO_PENDING_SERVICE_STOP
    private var serviceStopWatchdog: Runnable? = null
    /** Makes generation validation atomic with ownership/global session mutations. */
    private val sessionOwnershipLock = Any()
    /** Telecom call instance represented by the media bridge, or zero when unknown. */
    private val mediaCallInstance = AtomicLong(NO_CALL_INSTANCE)
    private var uplinkMissingNotified = false
    /** Phone-local menu/wait inject — drop agent PCM so it does not double-play. */
    @Volatile private var localMenuPlaying = false
    @Volatile private var localWaitPlaying = false
    /** Only one "please wait" clip per call (prevents double play). */
    @Volatile private var localWaitPlayedThisCall = false
    /** Drop agent binary frames while the local wait clip owns the uplink. */
    @Volatile private var dropAgentPcm = false
    private var localMenuJob: Job? = null
    private var localWaitJob: Job? = null
    private var answerJob: Job? = null
    private var answerRetryJob: Job? = null
    private var callStateWatchdogJob: Job? = null
    @Volatile private var answerScheduled = false
    /** Ring preview "Answer" on this call could not pick it up after the AI's answer was called off ([performLiveAnswer]). */
    @Volatile private var liveAnswerRetry = NO_CALL_INSTANCE
    @Volatile private var lastRingingSignalAt = 0L
    /** [ensureHeavyInit] ran. */
    private var heavyInitDone = false
    /** Ringing call waiting for the agent's `answer_plan`. */
    @Volatile private var pendingAnswerPlan: CompletableDeferred<AnswerPlan>? = null
    /** The agent did not come up in time: this ringing call is left ringing, not answered. */
    @Volatile private var ringGivenUp = false
    /** The agent's `answer_plan` said `reject` for the call that is ringing. */
    @Volatile private var answerRejected = false

    /** The agent's `answer_plan` declined this ring (for the `incoming_cancel` reason only). */
    @Volatile private var ringDeclinedByPlan = false
    /** OFFHOOK left without AI: a call dialed by hand, or its direction stayed unknown. */
    @Volatile private var offhookWithoutAi = false
    private var offhookRecheckJob: Job? = null
    /** Started when the media connection drops; ends the call if it stays down. */
    private var mediaLostJob: Job? = null
    /** Control messages that found the connection closed; sent after the next hello. */
    private val pendingControlJson = java.util.concurrent.ConcurrentLinkedQueue<org.json.JSONObject>()
    /** Last call state (ringing/active vs idle) reported to the agent in `status`. */
    @Volatile private var reportedInCall: Boolean? = null
    /** Result of a switch the agent asked for, found at start-up because the app was
     * stopped while the root script ran; sent as `set_mode_result` once connected.
     */
    private val unreportedResult = java.util.concurrent.atomic.AtomicReference<PhoneModeManager.ApplyLog?>(null)
    /**
     * The call this app sent its answer for (its instance; 0 = sent, call not known), null
     * while none was sent or the attempt failed. A ring that goes up while
     * [answerScheduled] and not as this call was answered somewhere else (a headset, the
     * car, a watch): the owner took it ([answeredOutsideBageo]).
     */
    @Volatile private var answerIssuedFor: Long? = null
    /** The whitelist call that rings the owner directly (its instance; 0 = not known). */
    @Volatile private var whitelistInstance = NO_CALL_INSTANCE
    @Volatile private var pendingUrgentPromptId: String? = null
    @Volatile private var activeTakeoverCaller: String = ""
    @Volatile private var activeTakeoverCallerName: String = ""
    @Volatile private var activeUrgentReason: String = ""
    private val modeListener = PhoneModeManager.Listener { mode ->
        mainHandler.post { onPhoneModeChanged(mode) }
    }
    /** "Let AI answer" on the ring preview: the ring wait ends now. A new one for each ring. */
    @Volatile private var answerNowSignal = CompletableDeferred<Unit>()
    /** Live call notice: rebuilt at most once a second while the hub's state changes. */
    private var liveNoticeAt = 0L
    private var liveNoticePosted = false
    /** The AI's call notice has been posted once in this call (its one alert is used up). */
    @Volatile private var liveAlerted = false
    @Volatile private var callStartedAtMs = 0L
    private var liveAlertToRun = LiveAlert.NONE
    private var liveHeadsUpTitle = ""
    private var liveHeadsUpText = ""
    private val liveListener: (LiveState?) -> Unit = { onLiveStateChanged() }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        WakeAlarm.watch(this)
        audioGuard = LocalAudioGuard(this)
        telephonyManager = getSystemService(TELEPHONY_SERVICE) as TelephonyManager
        PhoneModeManager.addListener(modeListener)
        if (BuildConfig.STANDALONE) {
            // Started again during a call (the app's process was stopped): who has the call
            // and the AI's own dial come back for that very call once Telecom hands it over.
            CallStateStore.load(this)
            CallStateStore.takeRestoredDial()?.let { adoptRestoredDial(it) }
            // A ring volume an alert raised and could not put back before a restart.
            OwnerRing.restoreLeftRingVolume(this)
            // After an emergency call: the notice comes back after a restart while the pause
            // lasts, and the agent hears when it ends.
            EmergencyPause.showNotice(this)
            scheduleEmergencyPauseEnd()
            LiveCallHub.addListener(liveListener)
        }
        if (isStandaloneQuietNormal()) {
            // A normal phone with nothing to do: the start that created the service most
            // likely ends it right away, so the agent and the root check wait until needed.
            Log.i(TAG, "standalone normal phone: start-up work deferred")
        } else {
            ensureHeavyInit()
        }
    }

    /** Until when (elapsed realtime) a normal phone stays connected for a reminder text; 0: not. */
    @Volatile private var remindUntil = 0L
    private var remindLock: PowerManager.WakeLock? = null

    /** Standalone normal phone with the console not on screen: the service has nothing to do. */
    private fun isStandaloneQuietNormal(): Boolean =
        BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this) && !consoleLinkWanted()

    /**
     * Standalone normal phone: the control connection stays up while the console is on
     * screen, for [CONSOLE_LINK_LINGER_MS] after it left, and while a call the agent
     * dialed (AI call) is in progress, so AI calls and text replies work. Calls are not
     * muted and Bageo does not take the phone app role for this.
     */
    private fun consoleLinkWanted(): Boolean {
        if (!BuildConfig.STANDALONE || Prefs.isAiCallEnabled(this)) return false
        if (consoleVisible || SystemClock.elapsedRealtime() < consoleLinkUntil) return true
        return pendingOutboundCallId != null || callActive || anyCallBusy
    }

    /** Standalone normal phone: connect for the console (calls are left alone). */
    private fun openConsoleLink() {
        mainHandler.removeCallbacks(consoleLinkCheck)
        // Opened after the console left (a switch to a normal phone just then): it still ends.
        if (!consoleVisible) {
            scheduleConsoleLinkCheck((consoleLinkUntil - SystemClock.elapsedRealtime()).coerceAtLeast(0L))
        }
        registerPhoneCallbacks()
        startControlClient()
        Log.i(TAG, "standalone normal phone: console on screen, control connected, calls untouched")
    }

    /**
     * Standalone normal phone, woken for a reminder text: the agent and the control
     * connection until the texts have gone, then the service stops. Calls are left alone:
     * no phone callbacks, and a dial the agent asks for is refused ([handlePlaceCall]).
     */
    private fun openRemindLink(dueAt: Long) {
        if (remindLock == null) {
            remindLock = getSystemService(PowerManager::class.java)
                ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bageo:reminder")
                ?.apply { setReferenceCounted(false) }
        }
        keepRemindLink((dueAt - System.currentTimeMillis()).coerceIn(0L, WakeAlarm.LEAD_MS + WakeAlarm.MIN_STEP_MS))
        // After [remindUntil] is set: the service stays in the foreground while it is.
        enterForeground()
        startControlClient()
        Log.i(TAG, "standalone normal phone: connected for a reminder text, calls left alone")
    }

    /** Any thread: stay connected for [REMIND_LINGER_MS] after `waitMs` from now. */
    private fun keepRemindLink(waitMs: Long = 0L) {
        val delay = waitMs + REMIND_LINGER_MS
        remindUntil = maxOf(remindUntil, SystemClock.elapsedRealtime() + delay)
        val left = remindUntil - SystemClock.elapsedRealtime()
        remindLock?.acquire(left + REMIND_LINGER_MS)
        mainHandler.removeCallbacks(remindLinkEnd)
        mainHandler.postDelayed(remindLinkEnd, left)
    }

    private val remindLinkEnd = Runnable { closeRemindLink() }

    private fun closeRemindLink() {
        remindUntil = 0L
        remindLock?.let { if (it.isHeld) it.release() }
        // In use for something else by now: that decides when the service ends.
        if (Prefs.isAiCallEnabled(this) || PhoneModeManager.isSwitchingTo(Prefs.PHONE_MODE_AI)) return
        stopForeground(STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
        if (consoleLinkWanted()) return
        stopControlClient()
        stopSelf()
        Log.i(TAG, "standalone normal phone: reminder done, service stopped")
    }

    private val consoleLinkCheck = Runnable { closeConsoleLinkIfUnused() }

    private fun scheduleConsoleLinkCheck(delayMs: Long = 0L) {
        mainHandler.removeCallbacks(consoleLinkCheck)
        mainHandler.postDelayed(consoleLinkCheck, delayMs)
    }

    /** Main thread: the console link is no longer needed (normal phone, console gone, no AI call). */
    private fun closeConsoleLinkIfUnused() {
        if (!BuildConfig.STANDALONE || Prefs.isAiCallEnabled(this)) return
        // On its way to AI mode: the switch arms the service itself.
        if (PhoneModeManager.isSwitchingTo(Prefs.PHONE_MODE_AI)) return
        if (consoleLinkWanted()) {
            if (!consoleVisible) scheduleConsoleLinkCheck(CONSOLE_LINK_RECHECK_MS)
            return
        }
        callStateWatchdogJob?.cancel()
        callStateWatchdogJob = null
        unregisterPhoneCallbacks()
        // A reminder text is still on its way: [closeRemindLink] ends the service after it.
        if (remindUntil > 0L) return
        stopControlClient()
        stopForeground(STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
        stopSelf()
        Log.i(TAG, "standalone normal phone: console closed, control connection and service stopped")
    }

    /** Starts with no service work to do: in a quiet normal phone these end the service at once. */
    private fun isPlainStart(action: String?): Boolean =
        action == null || action == ACTION_START || action == ACTION_REFRESH_NOTIF

    /**
     * The service's start-up work (agent, SMS, SIM watch, root mode check), done once,
     * when the service first has something to do.
     */
    private fun ensureHeavyInit() {
        if (heavyInitDone) return
        heavyInitDone = true
        if (BuildConfig.STANDALONE) {
            wakeController = CallWakeController.create(this)
            EmbeddedAgent.ensureStarted(this)
        }
        smsSender = SmsSender(this) { msg -> sendControlOrQueue(msg) }
        watchSimChanges()
        removeOldVoiceCopies()
        if (Prefs.legacyAiSwitchOff(this) && !Prefs.hasPhoneModeFile(this)) {
            Log.w(
                TAG,
                "the old 'AI answering' switch was off; this version answers with the AI " +
                    "until 'AI answers my calls' is turned off",
            )
        }
        // Finish an interrupted switch, follow the module's mode file, and pick up the
        // result of a switch whose answer was lost when the app was stopped.
        PhoneModeManager.syncFromRoot(this) { log ->
            unreportedResult.set(log)
            flushUnreportedResult()
        }
    }

    /**
     * Earlier versions kept every AI sentence of every call as a sound file in the
     * phone's cache (`tts_pcm`) and never deleted them: remove what is left (off the main thread).
     */
    private fun removeOldVoiceCopies() {
        val dir = File(createDeviceProtectedStorageContext().cacheDir, OLD_VOICE_COPY_DIR)
        scope.launch {
            try {
                if (!dir.exists()) return@launch
                val files = dir.listFiles()?.size ?: 0
                val removed = dir.deleteRecursively()
                Log.i(TAG, "old AI voice copies removed files=$files ok=$removed")
            } catch (e: Exception) {
                Log.w(TAG, "old AI voice copies not removed: ${e.message}")
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action
        // A normal phone sending a reminder text: a plain start does not end that early.
        if (remindUntil > 0L && isPlainStart(action) && isStandaloneQuietNormal()) return START_NOT_STICKY
        if (BuildConfig.STANDALONE && action != ACTION_STOP && !Prefs.isAiCallEnabled(this)) {
            // The phone may have become an AI phone behind the app's back (the module's
            // script run by hand): follow it before a normal phone stops here (quick reads only).
            PhoneModeManager.reconcileStandalone(this, "service start ${action ?: "sticky"}")
        }
        if (isPlainStart(action) && isStandaloneQuietNormal() && !callActive && !ownerHandlingCallFlag) {
            // Normal phone: an outside start (app screen, boot, sticky restart) has nothing
            // to do. Enter the foreground as Android requires, then stop at once.
            enterForeground()
            stopForeground(STOP_FOREGROUND_REMOVE)
            getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
            stopSelf()
            Log.i(TAG, "standalone normal phone: start ${action ?: "sticky"} ignored, service stopped")
            return START_NOT_STICKY
        }
        if (action != ACTION_STOP) {
            cancelPendingServiceStop("new start action=${action ?: "sticky"}")
            ensureHeavyInit()
            if (BuildConfig.STANDALONE) {
                EmbeddedAgent.ensureStarted(this)
            }
        }
        // Bageo over USB hands its link key with the start (never logged).
        intent?.getStringExtra(PhoneLinkAuth.EXTRA_LINK_KEY)?.let { onLinkKey(it) }
        intent?.getStringExtra(EXTRA_CALLER_ID)?.trim()?.takeIf { it.isNotEmpty() }?.let {
            val instanceId = intent?.getLongExtra(EXTRA_CALL_INSTANCE_ID, NO_CALL_INSTANCE) ?: NO_CALL_INSTANCE
            if (!acceptsCallerIdFor(instanceId)) {
                // A second (waiting) call's number must not replace the number of the call that is up.
                Log.i(TAG, "EXTRA_CALLER_ID ignored: not the call in progress (instance=$instanceId)")
                return@let
            }
            Prefs.setLastCallerId(this, it)
            Log.i(TAG, "EXTRA_CALLER_ID stashed len=${it.length}")
            // InCall/screening EXTRA can arrive after media hello already went out empty.
            forwardCallerIdIfMediaLive(it)
        }
        when (action) {
            ACTION_STOP -> {
                disarmAndStop(startId)
                return START_NOT_STICKY
            }
            ACTION_SMOKE_CONNECT -> {
                armWatcher()
                scope.launch {
                    startCallSession(smoke = true)
                    Log.i(TAG, "SMOKE_CONNECT: bridge session forced (no cellular call)")
                }
            }
            ACTION_CALL_RINGING -> {
                lastRingingSignalAt = SystemClock.elapsedRealtime()
                armWatcher()
                if (Prefs.isAiCallEnabled(this)) {
                    Log.i(TAG, "explicit Telecom RINGING — schedule AI answer")
                    handleCallState(TelephonyManager.CALL_STATE_RINGING)
                }
            }
            ACTION_CALL_ACTIVE -> {
                armWatcher()
                Log.i(TAG, "explicit Telecom ACTIVE — start/recover media now")
                handleExplicitCallActive(intent.getLongExtra(EXTRA_CALL_INSTANCE_ID, NO_CALL_INSTANCE))
            }
            ACTION_CALL_ENDED -> {
                // SilentInCallService uses startForegroundService for this action. The
                // service may have been recreated, so enter foreground before teardown.
                armWatcher()
                // Never synthesize IDLE: an older call can be removed after a newer call
                // is already OFFHOOK. Reconcile against Telecom's aggregate state.
                Log.i(TAG, "explicit Telecom call removed — reconcile actual call state")
                handleExplicitCallEnded(intent.getLongExtra(EXTRA_CALL_INSTANCE_ID, NO_CALL_INSTANCE))
            }
            ACTION_CALL_WAITING_REJECTED -> {
                armWatcher()
                sendCallWaitingRejected(
                    callerId = intent?.getStringExtra(EXTRA_WAITING_CALLER_ID).orEmpty(),
                    simCountry = intent?.getStringExtra(EXTRA_SIM_COUNTRY).orEmpty(),
                    simSubId = intent?.getIntExtra(EXTRA_SIM_SUB_ID, -1)?.takeIf { SimSubscriptions.isValid(it) },
                )
            }
            ACTION_SET_ENABLED -> {
                // Older entry point (adb): on = the AI answers, off = normal phone.
                val en = intent.getBooleanExtra(EXTRA_ENABLED, true)
                armWatcher()
                val target = if (en) Prefs.PHONE_MODE_AI else Prefs.PHONE_MODE_NORMAL
                PhoneModeManager.requestSwitch(this, target, callBusy = isCallBusy()) { result ->
                    Log.i(TAG, "SET_ENABLED=$en → ok=${result.ok} mode=${result.mode} error=${result.error}")
                }
            }
            ACTION_OWNER_TAKEOVER -> {
                if (BuildConfig.STANDALONE) {
                    performOwnerTakeover(
                        intent?.getStringExtra(EXTRA_URGENT_ID),
                        buttonInstance(intent),
                        intent?.getBooleanExtra(EXTRA_FROM_SCREEN, false) == true,
                    )
                }
                armWatcher()
            }
            ACTION_DECLINE_URGENT -> {
                armWatcher()
                if (BuildConfig.STANDALONE) {
                    performDeclineUrgent(intent?.getStringExtra(EXTRA_URGENT_ID).orEmpty())
                }
            }
            ACTION_WHITELIST_ANSWER -> {
                if (BuildConfig.STANDALONE) {
                    performWhitelistAnswer(buttonInstance(intent), intent?.getBooleanExtra(EXTRA_FROM_SCREEN, false) == true)
                }
                armWatcher()
            }
            ACTION_WHITELIST_HAND_AI -> {
                if (BuildConfig.STANDALONE) {
                    performWhitelistHandToAi(buttonInstance(intent))
                }
                armWatcher()
            }
            ACTION_WHITELIST_REJECT -> {
                if (BuildConfig.STANDALONE) {
                    performWhitelistReject(buttonInstance(intent))
                }
                armWatcher()
            }
            ACTION_OWNER_HANGUP -> {
                armWatcher()
                if (BuildConfig.STANDALONE) {
                    performOwnerHangup(buttonInstance(intent))
                }
            }
            ACTION_REFRESH_NOTIF -> {
                armWatcher()
            }
            ACTION_SWITCH_TO_NORMAL -> {
                armWatcher()
                if (BuildConfig.STANDALONE) {
                    Prefs.markManualModeSwitch(this)
                    PhoneModeManager.requestSwitch(this, Prefs.PHONE_MODE_NORMAL, callBusy = isCallBusy()) { result ->
                        Log.i(TAG, "notif switch normal ok=${result.ok} err=${result.error}")
                    }
                }
            }
            ACTION_CONSOLE_VISIBLE -> {
                if (BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this)) openConsoleLink() else armWatcher()
            }
            ACTION_REMIND -> {
                if (BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this)) {
                    openRemindLink(intent.getLongExtra(EXTRA_REMIND_AT, 0L))
                    return START_NOT_STICKY
                }
                armWatcher()
            }
            else -> armWatcher()
        }
        return START_STICKY
    }

    /**
     * Foreground with the types the mode needs: microphone (and phone call on 14+) in
     * AI mode, phone call only in normal mode (the app holds no phone role then, and a
     * microphone service started in the background can be refused). A refusal must
     * not crash the app: it falls back to the plain call, and failing that only logs,
     * so the control connection still comes up.
     */
    private fun enterForeground() {
        val notification = buildNotification(getString(R.string.notification_text_armed))
        val type = when {
            Build.VERSION.SDK_INT < Build.VERSION_CODES.Q -> null
            !Prefs.isAiCallEnabled(this) -> ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ->
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL
            // Standalone: the call notification is a call style one; it goes with a phone call service.
            BuildConfig.STANDALONE ->
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL
            else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        }
        try {
            if (type != null) startForeground(NOTIF_ID, notification, type) else startForeground(NOTIF_ID, notification)
        } catch (e: Exception) {
            Log.e(TAG, "startForeground type=$type refused", e)
            try {
                startForeground(NOTIF_ID, notification)
            } catch (e2: Exception) {
                Log.e(TAG, "startForeground refused; the service keeps going without it", e2)
            }
        }
        if (shouldHideIdleNotification()) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        }
        runLiveAlert()
    }

    private fun shouldHideIdleNotification(): Boolean =
        BuildConfig.STANDALONE &&
            !Prefs.isAiCallEnabled(this) &&
            !anyCallBusy &&
            !callActive &&
            !answerScheduled &&
            !ownerHandlingCallFlag &&
            remindUntil == 0L

    private fun armWatcher() {
        enterForeground()
        if (!Prefs.isAiCallEnabled(this)) {
            // Normal phone mode: restore mic/audio immediately.
            audioGuard?.stopHoldLoop()
            audioGuard?.restore()
            try {
                (getSystemService(AUDIO_SERVICE) as android.media.AudioManager).isMicrophoneMute = false
            } catch (e: Exception) {
                Log.w(TAG, "microphone unmute: ${e.message}")
            }
            if (BuildConfig.STANDALONE) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
                if (consoleLinkWanted()) {
                    openConsoleLink()
                } else {
                    unregisterPhoneCallbacks()
                    stopControlClient()
                    stopSelf()
                    Log.i(TAG, "standalone normal mode: service stopped, original phone active")
                }
                return
            }
            registerPhoneCallbacks()
            startControlClient()
            Log.i(TAG, "normal phone mode: service connected, calls left alone")
            return
        }
        ensureHeavyInit()
        if (PhoneModeManager.isSwitchingTo(Prefs.PHONE_MODE_NORMAL)) {
            // The app's copy says AI until the script has made this a normal phone: no
            // muting and no phone app role grab that would fight it.
            registerPhoneCallbacks()
            startControlClient()
            Log.i(TAG, "switching to a normal phone: not muting, phone app left alone")
            return
        }
        if (BuildConfig.STANDALONE && Prefs.isStandaloneDailySound(this) && isPhoneQuiet()) {
            // Daily Sound with no call: nothing stays turned down. This also puts back what
            // a Daily Sound call changed; after the silent AI mode only the microphone and
            // speaker go back (the module has just set the volumes, which the guard saved as zero).
            audioGuard?.settleForDailySound()
        } else {
            audioGuard?.applyHardMute()
        }
        scope.launch(Dispatchers.IO) { DialerRoleHelper.ensureRoles(applicationContext) }
        registerPhoneCallbacks()
        // After crash restart, TelephonyCallback may never re-deliver the state edge
        // (RINGING/OFFHOOK already sticky). Poll and fire handleCallState now so
        // ACTIVE→media hello does not sit ~8s waiting for a phantom OFFHOOK edge.
        catchUpCallState(reason = "armWatcher")
        if (!BuildConfig.STANDALONE || effectiveCallState() != TelephonyManager.CALL_STATE_IDLE) {
            startCallStateWatchdog()
        }
        startControlClient()
        Log.i(
            TAG,
            "armed silent-local watcher defaultDialer=${DialerRoleHelper.isDefaultDialer(this)} " +
                "muteHoldMs=${LocalAudioGuard.HOLD_INTERVAL_MS}",
        )
    }

    private fun registerPhoneCallbacks() {
        val tm = telephonyManager ?: return
        var freshlyRegistered = false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            if (telephonyCallback == null) {
                val cb = object : TelephonyCallback(), TelephonyCallback.CallStateListener {
                    override fun onCallStateChanged(state: Int) = handleCallState(state)
                }
                telephonyCallback = cb
                try {
                    tm.registerTelephonyCallback(mainExecutor, cb)
                    freshlyRegistered = true
                } catch (t: Throwable) {
                    telephonyCallback = null
                    Log.e(TAG, "registerTelephonyCallback failed; watchdog remains active", t)
                }
            }
        } else {
            if (legacyListener == null) {
                @Suppress("DEPRECATION")
                val listener = object : PhoneStateListener() {
                    @Deprecated("Deprecated in Java")
                    override fun onCallStateChanged(state: Int, phoneNumber: String?) {
                        if (!phoneNumber.isNullOrBlank()) {
                            Prefs.setLastCallerId(this@CallAudioService, phoneNumber)
                        }
                        handleCallState(state)
                    }
                }
                legacyListener = listener
                @Suppress("DEPRECATION")
                tm.listen(listener, PhoneStateListener.LISTEN_CALL_STATE)
                freshlyRegistered = true
            }
        }
        if (freshlyRegistered) {
            catchUpCallState(reason = "register")
        }
    }

    /**
     * Sticky call-state recovery: if register/arm happens while already RINGING or
     * OFFHOOK (post-crash, late START intent), fire [handleCallState] without waiting
     * for a new edge. IDLE tears down only when local state still looks active.
     * Double-fire is guarded in handleCallState (answerScheduled / callActive).
     */
    private fun catchUpCallState(reason: String) {
        val state = effectiveCallState() ?: return
        when (state) {
            TelephonyManager.CALL_STATE_RINGING,
            TelephonyManager.CALL_STATE_OFFHOOK,
            -> {
                Log.i(TAG, "callState catch-up ($reason): state=$state → handleCallState now")
                try {
                    handleCallState(state)
                } catch (t: Throwable) {
                    Log.e(TAG, "callState catch-up handle failed ($reason)", t)
                }
            }
            TelephonyManager.CALL_STATE_IDLE -> {
                if (isIdleInsideRing()) {
                    Log.i(TAG, "callState catch-up ($reason): IDLE while Telecom still rings — keep scheduled answer")
                } else if (callActive || answerScheduled || bridge != null || injector != null) {
                    Log.w(TAG, "callState catch-up ($reason): IDLE with stale session — tear down")
                    handleCallState(state)
                } else {
                    Log.i(TAG, "callState catch-up ($reason): IDLE")
                }
            }
            else -> Log.i(TAG, "callState catch-up ($reason): other=$state")
        }
    }

    /**
     * Telephony callbacks are edge-triggered and can be missed after process/service churn.
     * Poll quietly while armed and act only on a state change or an inconsistent session.
     */
    private fun startCallStateWatchdog() {
        if (callStateWatchdogJob?.isActive == true) return
        callStateWatchdogJob = scope.launch {
            // Seed so the first poll is not a synthetic OFFHOOK/ACTIVE edge.
            var lastState: Int? = effectiveCallState()
            while (isActive) {
                val state = effectiveCallState()
                if (state != null) {
                    val awaitingEarlyRingBind =
                        state == TelephonyManager.CALL_STATE_IDLE && isIdleInsideRing()
                    val recoveryNeeded = when (state) {
                        // A ring the agent was not ready for or handed to the owner is left alone.
                        TelephonyManager.CALL_STATE_RINGING ->
                            shouldRecoverRingingInWatchdog(
                                answerScheduled = answerScheduled,
                                callActive = callActive,
                                ringGivenUp = ringGivenUp,
                                ownerHandlingCall = BuildConfig.STANDALONE && ownerHandlingCallFlag,
                            )
                        // Do not treat a live media WS as missing just because a
                        // duplicate OFFHOOK/ACTIVE race cleared a local flag. A call
                        // left without AI (dialed by hand) is not a missing session.
                        TelephonyManager.CALL_STATE_OFFHOOK ->
                            !callActive && bridge == null && injector == null && !offhookWithoutAi
                        TelephonyManager.CALL_STATE_IDLE ->
                            !awaitingEarlyRingBind &&
                                (callActive || answerScheduled || bridge != null || injector != null)
                        else -> false
                    }
                    if ((state != lastState && !awaitingEarlyRingBind) || recoveryNeeded) {
                        Log.i(
                            TAG,
                            "callState watchdog state=$state previous=$lastState recovery=$recoveryNeeded",
                        )
                        handleCallState(state)
                        lastState = state
                    }
                    if (BuildConfig.STANDALONE &&
                        state == TelephonyManager.CALL_STATE_IDLE &&
                        !awaitingEarlyRingBind &&
                        !callActive &&
                        !answerScheduled &&
                        bridge == null &&
                        injector == null &&
                        !ownerHandlingCallFlag
                    ) {
                        Log.i(TAG, "standalone watchdog idle — pausing until next call")
                        break
                    }
                }
                delay(CALL_STATE_WATCHDOG_MS)
            }
        }
    }

    private fun unregisterPhoneCallbacks() {
        val tm = telephonyManager ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            telephonyCallback?.let { tm.unregisterTelephonyCallback(it) }
            telephonyCallback = null
        } else {
            @Suppress("DEPRECATION")
            legacyListener?.let { tm.listen(it, PhoneStateListener.LISTEN_NONE) }
            legacyListener = null
        }
    }

    /** ACTIVE is an asynchronous service intent, never evidence that OFFHOOK still holds. */
    private fun handleExplicitCallActive(instanceId: Long) {
        if (SilentInCallService.isAddCallActiveOrMerged()) {
            keepMediaForAddCall("explicit ACTIVE instance=$instanceId")
            return
        }
        val live = SilentInCallService.isLiveCallInstance(instanceId)
        val selected = SilentInCallService.currentActiveCallInstanceId()
        val state = effectiveCallState()
        if (
            instanceId == NO_CALL_INSTANCE || live != true || selected != instanceId ||
            state != TelephonyManager.CALL_STATE_OFFHOOK
        ) {
            Log.w(TAG, "ignore stale ACTIVE instance=$instanceId live=$live selected=$selected state=$state")
            catchUpCallState(reason = "explicit-call-active-stale")
            return
        }
        if (BuildConfig.STANDALONE && !ownerHandlingCallFlag &&
            answeredOutsideBageo(answerScheduled, answerIssuedFor, instanceId)
        ) {
            takeCallAnsweredElsewhere("explicit ACTIVE instance=$instanceId", instanceId)
            return
        }
        if (SilentInCallService.isOwnCallInstance(instanceId) || (BuildConfig.STANDALONE && ownerHandlingCallFlag)) {
            Log.i(TAG, "ignore ACTIVE instance=$instanceId: owner handling call")
            if (BuildConfig.STANDALONE && ownerHandlingCallFlag) {
                stopLocalRingtone()
                cancelOwnerCallNotification()
                audioGuard?.restoreForOwnCall()
                SilentInCallService.unmuteOwnCall()
                launchOwnerCallUi(
                    mode = "in_call",
                    callerId = activeTakeoverCaller.ifBlank { currentCallerId() },
                    callerName = activeTakeoverCallerName,
                    reason = "",
                    urgentId = "",
                    instanceId = instanceId,
                )
            }
            return
        }
        if (BuildConfig.STANDALONE) startCallStateWatchdog()
        val current = mediaCallInstance.get()
        if (keepMediaIfSamePstnCall("explicit ACTIVE", instanceId)) {
            return
        }
        if (callActive || bridge != null || injector != null) {
            Log.i(TAG, "explicit ACTIVE switching media instance=$current -> $instanceId")
            endCallSession()
        }
        offhookWithoutAi = false
        val ours = isAgentOutboundCall(
            answeredRing = false,
            pendingOutbound = pendingOutboundCallId != null,
            systemOutgoing = systemCallOutgoing(instanceId),
            sdkInt = Build.VERSION.SDK_INT,
        )
        if (!ours && systemCallOutgoing(instanceId) == false) {
            dropUndialedPendingForIncoming()
        }
        prepareMediaHello(ours)
        if (ours) sendOutboundReady()
        startCallSession(smoke = false, callInstanceId = instanceId)
    }

    /** An old call's removal must not tear down the media session selected for a newer call. */
    private fun handleExplicitCallEnded(instanceId: Long) {
        // Telecom removed the call: an IDLE from now on is real, not a ring still on its way.
        if (BuildConfig.STANDALONE) lastRingingSignalAt = 0L
        val current = mediaCallInstance.get()
        if (instanceId != NO_CALL_INSTANCE && current != NO_CALL_INSTANCE && current != instanceId) {
            Log.i(TAG, "ignore stale ENDED instance=$instanceId current=$current")
            return
        }
        if (instanceId != NO_CALL_INSTANCE && current == NO_CALL_INSTANCE) {
            val selected = SilentInCallService.currentActiveCallInstanceId()
            if (selected == NO_CALL_INSTANCE || selected == instanceId) {
                Log.i(TAG, "explicit ENDED ending unbound media session instance=$instanceId")
                endCallSession()
            } else {
                Log.i(TAG, "explicit ENDED unbound keep; bind selected=$selected")
                mediaCallInstance.set(selected)
            }
            catchUpCallState(reason = "explicit-call-ended")
            return
        }
        if (instanceId != NO_CALL_INSTANCE && current == instanceId) {
            Log.i(TAG, "explicit ENDED ending matching media instance=$instanceId")
            endCallSession()
        }
        // Reconcile only against the aggregate Telecom state. A replacement call will send
        // its own ACTIVE intent with a fresh instance ID.
        catchUpCallState(reason = "explicit-call-ended")
    }

    private fun currentTelephonyCallState(): Int? = try {
        @Suppress("DEPRECATION")
        telephonyManager?.callState
    } catch (e: Exception) {
        Log.w(TAG, "callState poll failed: ${e.message}")
        null
    }

    private fun effectiveCallState(): Int? =
        resolveEffectiveCallState(currentTelephonyCallState(), SilentInCallService.effectiveTelecomCallState())

    private fun currentCallInstanceForTelephony(): Long {
        val fromInCall = SilentInCallService.currentActiveCallInstanceId()
        return if (fromInCall != NO_CALL_INSTANCE) fromInCall else mediaCallInstance.get()
    }

    /**
     * Duplicate ACTIVE / OFFHOOK / watchdog for the same PSTN call must keep the
     * existing media BridgeClient. Instance 0 means "not yet bound" and is the
     * same call once InCall publishes a real id. Distinct live instance ids are
     * a rapid re-call and still replace the session.
     */
    private fun isSamePstnCall(current: Long, incoming: Long): Boolean {
        if (current == incoming) return true
        if (current == NO_CALL_INSTANCE || incoming == NO_CALL_INSTANCE) return true
        return false
    }

    private fun keepMediaIfSamePstnCall(reason: String, incomingInstanceId: Long): Boolean {
        val current = mediaCallInstance.get()
        val hasSession = synchronized(sessionOwnershipLock) {
            callActive || bridge != null || injector != null
        }
        if (!hasSession) return false
        if (!isSamePstnCall(current, incomingInstanceId)) return false
        if (incomingInstanceId != NO_CALL_INSTANCE && current != incomingInstanceId) {
            mediaCallInstance.set(incomingInstanceId)
            Log.i(
                TAG,
                "$reason keep media WS (session-dedup) bind instance=$current -> $incomingInstanceId",
            )
        } else {
            Log.i(TAG, "$reason keep media WS (session-dedup) instance=$current")
        }
        return true
    }

    /**
     * Whitelist urgent call dialing or merged: calls the merge adds are the same call.
     * Keep the media session as it is; never start another one (no bridge, no AI, no
     * injected audio) and never switch it to another instance.
     */
    private fun keepMediaForAddCall(reason: String) {
        val hasSession = synchronized(sessionOwnershipLock) { callActive || bridge != null || injector != null }
        Log.i(
            TAG,
            "$reason: add_call dialing or merged — keep media instance=${mediaCallInstance.get()} " +
                "has_session=$hasSession (no new session, no AI)",
        )
    }

    private fun isSessionCurrent(generation: Long, callInstanceId: Long): Boolean =
        synchronized(sessionOwnershipLock) {
            callActive && sessionGeneration.get() == generation &&
                isSamePstnCall(mediaCallInstance.get(), callInstanceId)
        }

    private fun mutateCurrentSession(
        generation: Long,
        callInstanceId: Long,
        mutation: () -> Unit,
    ): Boolean = synchronized(sessionOwnershipLock) {
        if (
            !callActive || sessionGeneration.get() != generation ||
            !isSamePstnCall(mediaCallInstance.get(), callInstanceId)
        ) {
            false
        } else {
            mutation()
            true
        }
    }

    private fun handleCallState(state: Int) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post { handleCallState(state) }
            return
        }
        if (BuildConfig.STANDALONE && state == TelephonyManager.CALL_STATE_IDLE &&
            Prefs.isAiCallEnabled(this) && isIdleInsideRing()
        ) {
            // TelephonyManager can say IDLE while Telecom still rings (the service was just
            // woken by the ring, VoWiFi, a second SIM). The watchdog checks again shortly.
            Log.i(TAG, "IDLE ignored — Telecom still has the call (or it is on its way)")
            startCallStateWatchdog()
            return
        }
        reportCallState(state != TelephonyManager.CALL_STATE_IDLE)
        // A ring is not a place_call that has not reached DIALING/OFFHOOK, including
        // when AI answering is off (that path returns before the ring is handled).
        if (state == TelephonyManager.CALL_STATE_RINGING &&
            shouldCancelPendingForRing(pendingOutboundCallId, pendingOutboundDialed)
        ) {
            cancelPendingOutboundForIncoming()
        }
        if (!Prefs.isAiCallEnabled(this)) {
            if (!isNormalPhoneAgentCall(state)) {
                Log.i(TAG, "normal phone mode; leave call state=$state alone")
                if (BuildConfig.STANDALONE && state == TelephonyManager.CALL_STATE_IDLE) scheduleConsoleLinkCheck()
                return
            }
            Log.i(TAG, "normal phone mode: AI call the agent dialed, state=$state")
        }
        when (state) {
            TelephonyManager.CALL_STATE_RINGING -> {
                anyCallBusy = true
                if (BuildConfig.STANDALONE) {
                    enterForeground()
                    startCallStateWatchdog()
                }
                wakeController?.onCallActive("ringing")
                if (leaveRingForOwner(
                        SilentInCallService.ringingCallIsOwnersOnly(),
                        EmergencyPause.isActive(this),
                        BuildConfig.STANDALONE,
                    )
                ) {
                    // An emergency service calls back (either flavor), or any call within an
                    // hour of the owner's emergency call (standalone): never the AI. Checked
                    // before anything that ignores or mutes a ring. The local ring is
                    // standalone only.
                    Log.i(TAG, "RINGING for the owner (emergency callback or within an hour of an emergency call)")
                    if (callActive && SilentInCallService.hasEstablishedCall() == false) {
                        Log.w(TAG, "RINGING with stale local session — tear down")
                        endCallSession()
                    }
                    if (BuildConfig.STANDALONE) ringEveryCallForOwner()
                    return
                }
                if (BuildConfig.STANDALONE && ownerHandlingCallFlag) {
                    Log.i(TAG, "RINGING ignored (owner handling incoming call)")
                    return
                }
                if (answerScheduled) {
                    Log.i(TAG, "RINGING ignored (answer already scheduled)")
                    return
                }
                // The agent was not ready for this call: it keeps ringing (carrier missed
                // call / voicemail) and is not scheduled again.
                if (ringGivenUp) return
                val established = SilentInCallService.hasEstablishedCall()
                if (established == true) {
                    // Call waiting (SilentInCallService rejects the second call) or a
                    // ring next to a call dialed by hand: leave the call that is up alone.
                    Log.i(TAG, "RINGING ignored as call waiting (established call remains)")
                    return
                }
                if (callActive) {
                    if (established == null) {
                        Log.w(TAG, "RINGING while local session active; InCall state unavailable — keep current call")
                        return
                    }
                    // Keep only the ringing call's own number (never the stale session's).
                    val caller = SilentInCallService.ringingCallInfo()?.callerId.orEmpty()
                    Log.w(TAG, "RINGING with stale local session — tear down before answer")
                    endCallSession()
                    if (caller.isNotBlank()) Prefs.setLastCallerId(this, caller)
                }
                answerScheduled = true
                answerIssuedFor = null
                answerRejected = false
                ringDeclinedByPlan = false
                offhookWithoutAi = false
                answerNowSignal = CompletableDeferred()
                Log.i(TAG, "RINGING — wait agent CONTROL_IDLE (max ${AGENT_READY_TIMEOUT_MS}ms) then answer")
                audioGuard?.silenceRingingCall()
                audioGuard?.startHoldLoop()
                startControlClient()
                answerJob?.cancel()
                answerJob = scope.launch {
                    val ringAt = SystemClock.elapsedRealtime()
                    // Do not create an AudioTrack during RINGING. Android 16's
                    // AudioFlinger can block createTrack while Telecom is changing
                    // call mode, then abort audioserver and leave the call silent.
                    Log.i(TAG, "defer telephony AudioTrack until MODE_IN_CALL")
                    // Wait until the control path to the agent is live (or timeout).
                    val agentReady = waitForAgentControlReady(AGENT_READY_TIMEOUT_MS)
                    if (callActive) return@launch
                    if (!agentReady) {
                        ringGivenUp = true
                        answerScheduled = false
                        if (BuildConfig.STANDALONE) {
                            // The ring was silenced for the AI: give the call back to the
                            // owner (it rings, the call screen opens) instead of a silent ring.
                            Log.w(TAG, "agent not ready within ${AGENT_READY_TIMEOUT_MS}ms — the call goes to the owner")
                            handRingingCallToOwner("agent_not_ready", tellAgent = false)
                        } else {
                            // Answering now would give the caller dead air: leave the call
                            // ringing so the carrier's missed call / voicemail takes it.
                            Log.w(
                                TAG,
                                "agent not ready within ${AGENT_READY_TIMEOUT_MS}ms — not answering; " +
                                    "the call keeps ringing (missed call / voicemail)",
                            )
                        }
                        return@launch
                    }
                    // This call's own number and SIM, once SilentInCallService stored them.
                    val details = awaitRingingCallDetails(ringAt + CALL_INFO_WAIT_MS)
                    // Ring about once before answering, like a person reaching for the
                    // phone; the agent prepares the AI's opening line meanwhile.
                    val start = requestAnswerPlan(details)
                    var plan = start.plan
                    if (applyRingDecision(plan, details)) return@launch
                    val late = start.late
                    val waitMs = plan.delayMs - (SystemClock.elapsedRealtime() - ringAt)
                    if (late != null) {
                        // No decision yet: ring the usual time, and follow the agent's
                        // decision (reject, owner pickup, ring time) if it comes meanwhile.
                        val latePlan = when {
                            late.isCompleted -> late.await()
                            waitMs > 0 -> withTimeoutOrNull(waitMs) { late.await() }
                            else -> null
                        }
                        pendingAnswerPlan = null
                        if (latePlan != null) {
                            plan = latePlan.copy(delayMs = latePlan.delayMs.coerceIn(0L, MAX_ANSWER_RING_MS))
                            Log.i(
                                TAG,
                                "late answer_plan applied while ringing reject=${plan.reject} owner_pickup=${plan.ownerPickup}",
                            )
                            if (applyRingDecision(plan, details)) return@launch
                            waitBeforeAnswer(ringAt, plan.delayMs)
                        }
                    } else {
                        if (waitMs > 0) Log.i(TAG, "ring ${plan.delayMs}ms before answer — wait ${waitMs}ms more")
                        waitBeforeAnswer(ringAt, plan.delayMs)
                    }
                    if (callActive) return@launch
                    if (!aiMayTouchOwnersOnly(SilentInCallService.ringingCallIsOwnersOnly())) {
                        // An emergency service calls back: never answered or declined by the AI.
                        Log.i(TAG, "not answering: emergency callback (the owner's call)")
                        answerScheduled = false
                        sendIncomingCancel(CANCEL_OWNER_ANSWERED)
                        return@launch
                    }
                    if (answerRejected) {
                        rejectRingingCall()
                        return@launch
                    }
                    if (BuildConfig.STANDALONE && OwnerRing.isHandedToOwner()) {
                        // The call already rings for the owner (OwnerRing): nothing more to do.
                        answerScheduled = false
                        sendIncomingCancel(CANCEL_OWNER_ANSWERED)
                        return@launch
                    }
                    if (BuildConfig.STANDALONE && ownerHandlingCallFlag) {
                        // An owner pickup came just now, after the waiting above: ring the owner.
                        applyRingDecision(
                            AnswerPlan(
                                delayMs = 0L,
                                reject = false,
                                ownerPickup = true,
                                callerName = activeTakeoverCallerName,
                                reason = activeUrgentReason,
                            ),
                            details,
                        )
                        return@launch
                    }
                    answerSilently(details.instanceId)
                    Log.i(
                        TAG,
                        "acceptRingingCall after agentReady=$agentReady rang_ms=${SystemClock.elapsedRealtime() - ringAt}",
                    )
                }
            }
            TelephonyManager.CALL_STATE_OFFHOOK -> {
                anyCallBusy = true
                if (BuildConfig.STANDALONE) {
                    enterForeground()
                    startCallStateWatchdog()
                }
                wakeController?.onCallActive("offhook")
                if (BuildConfig.STANDALONE && ownerHandlingCallFlag) {
                    answerScheduled = false
                    answerJob?.cancel()
                    answerJob = null
                    stopLocalRingtone()
                    cancelOwnerCallNotification()
                    audioGuard?.stopHoldLoop()
                    audioGuard?.restoreForOwnCall()
                    SilentInCallService.unmuteOwnCall()
                    updateNotification()
                    launchOwnerCallUi(
                        mode = "in_call",
                        callerId = activeTakeoverCaller.ifBlank { currentCallerId() },
                        callerName = activeTakeoverCallerName,
                        reason = "",
                        urgentId = "",
                        instanceId = currentCallInstanceForTelephony(),
                    )
                    Log.i(TAG, "OFFHOOK ownerHandlingCallFlag=true — kept on phone for owner")
                    return
                }
                val answeredRing = answerScheduled
                val offhookInstance = currentCallInstanceForTelephony()
                if (BuildConfig.STANDALONE && answeredOutsideBageo(answeredRing, answerIssuedFor, offhookInstance)) {
                    // Answered before this app sent its answer for this call: a headset, the
                    // car or a watch. The owner took the call; the AI stays off it.
                    takeCallAnsweredElsewhere("OFFHOOK", offhookInstance)
                    return
                }
                // A reject that came after the answer went out: hang up before the AI joins.
                val lateReject = BuildConfig.STANDALONE && answeredRing && answerRejected
                answerScheduled = false
                ringGivenUp = false
                answerRejected = false
                answerJob?.cancel()
                answerJob = null
                answerRetryJob?.cancel()
                answerRetryJob = null
                if (lateReject) {
                    offhookWithoutAi = true
                    Log.i(TAG, "OFFHOOK after a late reject — hanging up before the AI joins")
                    performOwnerHangup()
                    return
                }
                val callInstanceId = currentCallInstanceForTelephony()
                if (SilentInCallService.isAddCallActiveOrMerged()) {
                    keepMediaForAddCall("OFFHOOK instance=$callInstanceId")
                    return
                }
                // Catch-up + callback can both fire OFFHOOK. Duplicate OFFHOOK/ACTIVE
                // for the same PSTN call (instance still 0, then InCall publishes the
                // real id) must keep the existing BridgeClient. A distinct live
                // Telecom call must never inherit the prior call's bridge or injector.
                if (keepMediaIfSamePstnCall("OFFHOOK", callInstanceId)) {
                    Log.i(TAG, "OFFHOOK ignored (same media session)")
                    return
                }
                if (callActive) {
                    Log.i(TAG, "OFFHOOK switching media instance=${mediaCallInstance.get()} -> $callInstanceId")
                    endCallSession()
                }
                // A call dialed by hand on this phone is the user's own call:
                // never attach the AI (it would greet into the ringback tone) and
                // give the owner the microphone and earpiece back.
                val outgoing = systemCallOutgoing(callInstanceId)
                val ours = isAgentOutboundCall(
                    answeredRing = answeredRing,
                    pendingOutbound = pendingOutboundCallId != null,
                    systemOutgoing = outgoing,
                    sdkInt = Build.VERSION.SDK_INT,
                )
                // Android 10+: a pending dial is ours only once the system says it is
                // outgoing. Direction not published yet → ask again, do not guess.
                if (
                    !ours && !answeredRing && pendingOutboundCallId != null && outgoing == null &&
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
                ) {
                    recheckOffhookDirection(answeredRing)
                } else {
                    val kind = classifyOffhook(
                        agentCallback = ours,
                        answeredRing = answeredRing,
                        ownCall = SilentInCallService.isOwnCallUp(),
                        emergency = SilentInCallService.isOwnersOnlyCallUp(),
                    )
                    when (kind) {
                        OffhookKind.OWN -> onOwnCallOffhook()
                        OffhookKind.UNKNOWN -> recheckOffhookDirection(answeredRing)
                        OffhookKind.AI -> startOffhookSession(callInstanceId, ours)
                    }
                }
            }
            TelephonyManager.CALL_STATE_IDLE -> {
                anyCallBusy = false
                if (BuildConfig.STANDALONE) {
                    stopLocalRingtone()
                    cancelOwnerCallNotification()
                    ownerHandlingCallFlag = false
                    pendingUrgentPromptId = null
                    activeTakeoverCaller = ""
                    activeTakeoverCallerName = ""
                    activeUrgentReason = ""
                }
                wakeController?.onCallIdle()
                Log.i(TAG, "IDLE — end call session")
                // A ring the agent's plan declined ended because of that decline.
                if ((answerScheduled || liveAnswerRetry != NO_CALL_INSTANCE) && !callActive) {
                    sendIncomingCancel(if (answerRejected || ringDeclinedByPlan) CANCEL_REJECTED else CANCEL_CALLER_HANGUP)
                }
                ringDeclinedByPlan = false
                answerScheduled = false
                liveAnswerRetry = NO_CALL_INSTANCE
                answerIssuedFor = null
                whitelistInstance = NO_CALL_INSTANCE
                lastRingingSignalAt = 0L
                ringGivenUp = false
                answerRejected = false
                offhookWithoutAi = false
                offhookRecheckJob?.cancel()
                offhookRecheckJob = null
                answerJob?.cancel()
                answerJob = null
                answerRetryJob?.cancel()
                answerRetryJob = null
                audioGuard?.stopHoldLoop()
                endCallSession()
                // No call left: nothing stored may reach the next call (a hidden number
                // must not pick up this call's number when the InCall data is late).
                Prefs.clearLastCallInfo(this)
                if (BuildConfig.STANDALONE && !OwnerRing.isHandedToOwner()) CallStateStore.clear()
                if (BuildConfig.STANDALONE && Prefs.isStandaloneDailySound(this)) {
                    audioGuard?.settleForDailySound()
                } else {
                    // Stay hard-muted while armed (idle watcher); do not restore yet.
                    audioGuard?.applyHardMute()
                }
                audioGuard?.refreshConsolePreview()
                updateNotification()
                // The call's notice is now the idle one (or gone): a held `ai_live` change and the
                // old channels still in use can be settled. Each catch-up of IDLE comes through here.
                if (BuildConfig.STANDALONE) {
                    try {
                        NotifyPolicy.onCallEnded(this)
                    } catch (e: Exception) {
                        Log.w(TAG, "notify settings not settled after the call: ${e.javaClass.simpleName}")
                    }
                }
                if (BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this)) scheduleConsoleLinkCheck()
            }
        }
    }

    /**
     * Standalone normal phone: [state] belongs to a call the agent dialed through the
     * console link (the AI talks on it). A ring is never one: the owner answers it.
     */
    private fun isNormalPhoneAgentCall(state: Int): Boolean =
        BuildConfig.STANDALONE &&
            state != TelephonyManager.CALL_STATE_RINGING &&
            (pendingOutboundCallId != null || callActive || synchronized(sessionOwnershipLock) { bridge != null })

    /** OFFHOOK of an incoming call or of the agent's `place_call`: start the AI session. */
    private fun startOffhookSession(callInstanceId: Long, agentOutbound: Boolean) {
        offhookWithoutAi = false
        if (!agentOutbound) dropUndialedPendingForIncoming()
        prepareMediaHello(agentOutbound)
        if (agentOutbound) sendOutboundReady()
        Log.i(TAG, "OFFHOOK — start silent stream session outbound=$agentOutbound")
        audioGuard?.applyHardMute()
        audioGuard?.startHoldLoop()
        startCallSession(smoke = false, callInstanceId = callInstanceId)
    }

    /** A call dialed by hand on the phone: no AI, Telecom and local mutes taken back. */
    private fun onOwnCallOffhook() {
        offhookWithoutAi = true
        Log.i(TAG, "OFFHOOK outgoing manual call — AI session not started; microphone and earpiece unmuted")
        audioGuard?.stopHoldLoop()
        SilentInCallService.unmuteOwnCall()
        audioGuard?.restoreForOwnCall()
        // Standalone: the call notification turns into the owner's call (hang up, back to the call screen).
        if (BuildConfig.STANDALONE) updateNotification()
    }

    /**
     * InCallService does not know the call yet (not bound, or onCallAdded not run): ask
     * again a few times off the main thread (onCallAdded runs there). Still unknown → the
     * AI is not attached; an explicit ACTIVE from SilentInCallService can still start it.
     */
    private fun recheckOffhookDirection(answeredRing: Boolean) {
        offhookWithoutAi = true
        Log.i(TAG, "OFFHOOK direction unknown (InCallService not bound) — check again")
        offhookRecheckJob?.cancel()
        offhookRecheckJob = scope.launch {
            var ownCall: Boolean? = null
            var outgoing: Boolean? = null
            for (attempt in 1..OUTGOING_CHECK_ATTEMPTS) {
                delay(OUTGOING_CHECK_RETRY_MS)
                ownCall = SilentInCallService.isOwnCallUp()
                outgoing = systemCallOutgoing(currentCallInstanceForTelephony())
                val ours = isAgentOutboundCall(
                    answeredRing,
                    pendingOutboundCallId != null,
                    outgoing,
                    Build.VERSION.SDK_INT,
                )
                if (ours || outgoing == false || ownCall != null) break
            }
            val decidedOwn = ownCall
            val decidedOut = outgoing
            mainHandler.post { resolveOffhookDirection(decidedOwn, answeredRing, decidedOut) }
        }
    }

    private fun resolveOffhookDirection(ownCall: Boolean?, answeredRing: Boolean, systemOutgoing: Boolean?) {
        if (effectiveCallState() != TelephonyManager.CALL_STATE_OFFHOOK) return
        val hasSession = synchronized(sessionOwnershipLock) {
            callActive || bridge != null || injector != null
        }
        if (hasSession) return
        val instanceId = currentCallInstanceForTelephony()
        val ours = isAgentOutboundCall(
            answeredRing,
            pendingOutboundCallId != null,
            systemOutgoing ?: systemCallOutgoing(instanceId),
            Build.VERSION.SDK_INT,
        )
        when (classifyOffhook(ours, answeredRing, ownCall, SilentInCallService.isOwnersOnlyCallUp())) {
            OffhookKind.AI -> startOffhookSession(instanceId, ours)
            OffhookKind.OWN -> onOwnCallOffhook()
            OffhookKind.UNKNOWN -> {
                Log.w(
                    TAG,
                    "OFFHOOK direction still unknown after ${OUTGOING_CHECK_ATTEMPTS * OUTGOING_CHECK_RETRY_MS}ms — " +
                        "restoring audio for own call",
                )
                onOwnCallOffhook()
            }
        }
    }

    private fun acceptViaTelecomManager(): Boolean {
        return try {
            val telecom = getSystemService(TELECOM_SERVICE) as TelecomManager
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                @Suppress("DEPRECATION")
                telecom.acceptRingingCall()
                Log.i(TAG, "acceptRingingCall issued via TelecomManager")
                true
            } else {
                false
            }
        } catch (e: SecurityException) {
            Log.w(TAG, "acceptRingingCall denied: ${e.message}")
            false
        } catch (e: Exception) {
            Log.w(TAG, "acceptRingingCall failed: ${e.message}")
            false
        }
    }

    /**
     * Answer the ringing call [expectedInstance] for the AI (0 = the call that rings, not
     * known when it was scheduled). Standalone: only while that very call still rings; the
     * answer is recorded for that call ([answerIssuedFor]) just before it goes out, and
     * taken back when no way of answering worked.
     */
    private fun answerSilently(expectedInstance: Long = NO_CALL_INSTANCE) {
        if (!aiMayTouchOwnersOnly(SilentInCallService.ringingCallIsOwnersOnly())) {
            Log.w(TAG, "AI answer refused: an emergency service calls back (the owner's call)")
            return
        }
        val target = if (expectedInstance != NO_CALL_INSTANCE) expectedInstance else SilentInCallService.ringingCallInstanceId()
        if (BuildConfig.STANDALONE && !stillRingsForAnswer(target)) {
            Log.w(TAG, "AI answer not sent: call instance=$target no longer rings")
            answerIssuedFor = null
            catchUpCallState(reason = "answer-target-gone")
            return
        }
        answerIssuedFor = target
        // Primary: Default Dialer InCallService.answer(STATE_AUDIO_ONLY) — reliable on Android 14–16.
        val answeredInCall = SilentInCallService.answerActiveIfHeld(target)
        if (answeredInCall) {
            Log.i(TAG, "answer via SilentInCallService instance=$target")
        } else if (!acceptViaTelecomManager()) {
            // Nothing went out: this call is not answered by the AI (yet); look again.
            answerIssuedFor = null
            Log.w(TAG, "AI answer failed instance=$target — state checked again")
            catchUpCallState(reason = "answer-failed")
        }
        // Verify transition out of RINGING; retry with TelecomManager + root fallback if still ringing.
        answerRetryJob?.cancel()
        answerRetryJob = scope.launch {
            for (attempt in 1..2) {
                delay(if (attempt == 1) 450L else 650L)
                if (callActive || ownerHandlingCallFlag || answerRejected) return@launch
                if (effectiveCallState() != TelephonyManager.CALL_STATE_RINGING) return@launch
                if (BuildConfig.STANDALONE && !stillRingsForAnswer(target)) {
                    Log.w(TAG, "answer retry stopped: call instance=$target no longer rings")
                    return@launch
                }
                Log.w(TAG, "call still RINGING after answer attempt #$attempt — retrying pickup")
                answerIssuedFor = target
                val inCallOk = withContext(Dispatchers.Main) { SilentInCallService.answerActiveIfHeld(target) }
                if (!inCallOk || attempt == 2) {
                    acceptViaTelecomManager()
                }
                if (attempt == 2) {
                    // KEYCODE_CALL: the system answers whatever call rings (`cmd telecom` has
                    // no command that answers a call), so only while that is surely this call.
                    val allowed = withContext(Dispatchers.Main) {
                        keyAnswerAllowed(
                            target,
                            SilentInCallService.isOnlyRingingCall(target),
                            SilentInCallService.ringingCallIsOwnersOnly() || (BuildConfig.STANDALONE && EmergencyPause.isActive(this@CallAudioService)),
                        )
                    }
                    if (allowed) {
                        val cmdOk = RootShell.run("input keyevent 5", 5).ok
                        Log.i(TAG, "root answer fallback attempt=$attempt ok=$cmdOk")
                    } else {
                        Log.w(TAG, "root answer fallback skipped: call instance=$target is not surely the call that rings — state checked again")
                        catchUpCallState(reason = "answer-key-skipped")
                    }
                }
            }
            if (!BuildConfig.STANDALONE) return@launch
            delay(ANSWER_GIVE_UP_MS)
            if (callActive || ownerHandlingCallFlag || answerRejected) return@launch
            if (effectiveCallState() != TelephonyManager.CALL_STATE_RINGING) return@launch
            Log.w(TAG, "call still RINGING after every answer attempt — the call goes to the owner")
            handRingingCallToOwner("answer_failed", tellAgent = true)
        }
    }

    /**
     * Call [instanceId] still rings, so an answer goes to it. Unknown call (0) or the
     * in-call service not bound: the ring itself decides (TelephonyManager).
     */
    private fun stillRingsForAnswer(instanceId: Long): Boolean {
        if (instanceId == NO_CALL_INSTANCE) return effectiveCallState() == TelephonyManager.CALL_STATE_RINGING
        return SilentInCallService.isRingingInstance(instanceId) ?: (effectiveCallState() == TelephonyManager.CALL_STATE_RINGING)
    }

    /**
     * The agent's decision for the ringing call: decline it, or ring the owner directly
     * (whitelist). True when the call is taken care of and the AI does not answer.
     */
    private fun applyRingDecision(plan: AnswerPlan, details: AgentCallDetails): Boolean {
        if (plan.reject || answerRejected) {
            // IDLE then tells the agent the ring ended because it was declined.
            ringDeclinedByPlan = true
            rejectRingingCall()
            return true
        }
        if (BuildConfig.STANDALONE && plan.ownerPickup) {
            ownerHandlingCallFlag = true
            offhookWithoutAi = true
            answerScheduled = false
            activeTakeoverCaller = details.callerId
            activeTakeoverCallerName = plan.callerName
            activeUrgentReason = plan.reason
            audioGuard?.stopHoldLoop()
            audioGuard?.restoreForOwnCall()
            SilentInCallService.unmuteOwnCall()
            whitelistInstance = details.instanceId.takeIf { it != NO_CALL_INSTANCE }
                ?: SilentInCallService.ringingCallInstanceId()
            // Ring, notice, card and screen as the "important caller" settings say.
            notifyAndLaunchOwnerUi(
                mode = "incoming_whitelist",
                callerId = details.callerId,
                callerName = plan.callerName,
                reason = plan.reason,
                urgentId = "",
                instanceId = whitelistInstance,
            )
            Log.i(TAG, "whitelist owner_pickup=true → ringing owner directly")
            return true
        }
        return false
    }

    /**
     * Standalone, an emergency callback or within an hour of an emergency call: every
     * incoming call that rings goes to the owner ([OwnerRing], once per call), also one
     * that rings next to a call that is up. SilentInCallService hands each over when it
     * is added; this makes sure of it when the ring shows up here.
     */
    private fun ringEveryCallForOwner() {
        val emergencyPause = EmergencyPause.isActive(this)
        for (info in SilentInCallService.ringingIncomingCalls()) {
            if (!info.ownersOnly && !emergencyPause) continue
            OwnerRing.handToOwner(
                this,
                info.instanceId,
                info.callerId,
                aiMissed = false,
                why = "ring during an emergency callback or the hour after an emergency call",
                emergency = true,
            )
        }
    }

    /**
     * Standalone: the AI could not take the ringing call (agent not up, or answering
     * failed). Its ring was silenced for the AI, so it goes back to the owner through
     * [OwnerRing] (shared with SilentInCallService's own hand-over, so it rings once):
     * Bageo rings, the call screen opens, the notification says the AI did not answer,
     * and a call the owner does not take gets a missed-call notice.
     */
    private fun handRingingCallToOwner(why: String, tellAgent: Boolean) {
        if (!BuildConfig.STANDALONE) return
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post { handRingingCallToOwner(why, tellAgent) }
            return
        }
        if (callActive || ownerHandlingCallFlag) return
        if (effectiveCallState() != TelephonyManager.CALL_STATE_RINGING) {
            Log.i(TAG, "AI did not answer ($why); the call no longer rings")
            return
        }
        // VoWiFi: TelephonyManager can still say RINGING after Telecom has put the call up.
        // An answered call is not handed back.
        if (SilentInCallService.effectiveTelecomCallState() == TelephonyManager.CALL_STATE_OFFHOOK) {
            Log.i(TAG, "Telecom already has the call up ($why) — not handed to the owner")
            return
        }
        val ringing = SilentInCallService.ringingCallInfo()
        val caller = ringing?.callerId.orEmpty().ifBlank { currentCallerId() }
        answerJob?.cancel()
        answerJob = null
        answerRetryJob?.cancel()
        answerRetryJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        answerScheduled = false
        ringGivenUp = true
        ownerHandlingCallFlag = true
        offhookWithoutAi = true
        activeTakeoverCaller = caller
        activeTakeoverCallerName = ""
        activeUrgentReason = ""
        audioGuard?.stopHoldLoop()
        // Only an agent that took the ring hears that it ended (a queued message would
        // reach a later call otherwise).
        if (tellAgent) sendIncomingCancel(CANCEL_ERROR)
        OwnerRing.handToOwner(
            this,
            ringing?.instanceId ?: currentCallInstanceForTelephony(),
            caller,
            aiMissed = true,
            why = why,
        )
        updateNotification()
        Log.w(TAG, "AI did not answer ($why) — call handed to the owner (ringing)")
    }

    /**
     * Standalone: the ringing call went up before this app answered it, so someone
     * answered on a headset, in the car or on a watch: the owner's call. No AI; the
     * microphone and earpiece come back, the call screen opens, and the agent drops the
     * AI session it warmed up for the ring.
     */
    private fun takeCallAnsweredElsewhere(where: String, instanceId: Long) {
        Log.i(TAG, "$where: the call was answered outside Bageo before the AI — the owner's call")
        answerJob?.cancel()
        answerJob = null
        answerRetryJob?.cancel()
        answerRetryJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        val wasScheduled = answerScheduled
        answerScheduled = false
        answerIssuedFor = null
        ringGivenUp = false
        answerRejected = false
        offhookWithoutAi = true
        ownerHandlingCallFlag = true
        if (activeTakeoverCaller.isBlank()) activeTakeoverCaller = currentCallerId()
        if (wasScheduled) sendIncomingCancel(CANCEL_OWNER_ANSWERED)
        stopLocalRingtone()
        cancelOwnerCallNotification()
        audioGuard?.stopHoldLoop()
        audioGuard?.restoreForOwnCall()
        SilentInCallService.unmuteOwnCall()
        updateNotification()
        launchOwnerCallUi(
            mode = "in_call",
            callerId = activeTakeoverCaller,
            callerName = activeTakeoverCallerName,
            reason = "",
            urgentId = "",
            instanceId = instanceId,
        )
    }

    /**
     * IDLE from TelephonyManager while the ring is still on: Telecom still has the call,
     * or the ring signal came moments ago and InCallService has not got the call yet.
     */
    private fun isIdleInsideRing(): Boolean {
        val signalAt = lastRingingSignalAt
        val since = if (signalAt == 0L) Long.MAX_VALUE else SystemClock.elapsedRealtime() - signalAt
        val telecomState = SilentInCallService.effectiveTelecomCallState()
        if (!BuildConfig.STANDALONE) {
            // Bridge: the rule as before (ring grace only while InCallService is not bound).
            return answerScheduled && !callActive && telecomState == null && since < RING_SIGNAL_GRACE_MS
        }
        return shouldHoldIdleForRing(
            callActive = callActive,
            answerScheduled = answerScheduled,
            telecomState = telecomState,
            telecomHasCalls = SilentInCallService.hasLiveCalls(),
            sinceRingSignalMs = since,
        )
    }

    /** No call anywhere: nothing rings, nothing is up, nothing is being answered. */
    private fun isPhoneQuiet(): Boolean =
        !callActive &&
            !answerScheduled &&
            !ownerHandlingCallFlag &&
            !anyCallBusy &&
            effectiveCallState() == TelephonyManager.CALL_STATE_IDLE &&
            !SilentInCallService.hasLiveCalls()

    /**
     * `incoming` → agent `answer_plan`: how long to ring (the agent starts the AI
     * session meanwhile). No reply within [ANSWER_PLAN_WAIT_MS] (older agent) → default;
     * Standalone keeps listening ([AnswerPlanStart.late]) so a late decision still counts.
     */
    private suspend fun requestAnswerPlan(details: AgentCallDetails): AnswerPlanStart {
        val plan = CompletableDeferred<AnswerPlan>()
        pendingAnswerPlan = plan
        val incoming = org.json.JSONObject()
            .put("type", "incoming")
            .put("serial", deviceSerial())
            .put("caller_id", details.callerId)
            .put("sim_country", details.simCountry)
            .put("sample_rate", BuildConfig.SAMPLE_RATE)
        details.simSubId?.let { incoming.put("sim_sub_id", it) }
        details.instanceId.takeIf { it != NO_CALL_INSTANCE }?.let { incoming.put("instance_id", it) }
        controlClient?.sendJson(incoming)
        Log.i(
            TAG,
            "incoming sent caller_len=${details.callerId.length} " +
                "sim_country=${details.simCountry.ifEmpty { "?" }} sim_sub_id=${details.simSubId ?: "?"}",
        )
        val answer = withTimeoutOrNull(ANSWER_PLAN_WAIT_MS) { plan.await() }
        if (answer == null) {
            Log.w(TAG, "no answer_plan within ${ANSWER_PLAN_WAIT_MS}ms — ring ${DEFAULT_ANSWER_RING_MS}ms")
            val keepListening = BuildConfig.STANDALONE
            if (!keepListening) pendingAnswerPlan = null
            return AnswerPlanStart(
                AnswerPlan(DEFAULT_ANSWER_RING_MS, reject = false),
                if (keepListening) plan else null,
            )
        }
        pendingAnswerPlan = null
        return AnswerPlanStart(answer.copy(delayMs = answer.delayMs.coerceIn(0L, MAX_ANSWER_RING_MS)), null)
    }

    /**
     * Ring until the AI answers: [agentDelayMs] from the agent, a little longer when the ring preview
     * is on and that is too short to see it ([LiveCallHub.ringMs]). "Let AI answer" ends it at once.
     */
    private suspend fun waitBeforeAnswer(ringAt: Long, agentDelayMs: Long) {
        val now = answerNowSignal
        while (true) {
            val target = LiveCallHub.ringMs(this, agentDelayMs).coerceIn(0L, MAX_ANSWER_RING_MS)
            val left = target - (SystemClock.elapsedRealtime() - ringAt)
            if (left <= 0) return
            if (withTimeoutOrNull(minOf(left, RING_WAIT_STEP_MS)) { now.await() } != null) {
                Log.i(TAG, "ring preview: the owner let the AI answer now")
                return
            }
        }
    }

    /**
     * Ring preview "Decline": the owner declines the call that rings for the AI (that very call
     * only), the same way as the agent's reject (endCall fallback, one retry). Declined: the AI's
     * answer is called off and the agent drops the session it warmed up. Not declined: nothing
     * changes, the AI answers as planned. True when the call was declined now.
     */
    private fun performLiveReject(buttonInstance: Long): Boolean {
        val target = ringingTargetFor(buttonInstance.takeIf { it != NO_CALL_INSTANCE } ?: SilentInCallService.ringingCallInstanceId())
        if (target == NO_CALL_INSTANCE || !ringsForPreview(target)) {
            Log.i(TAG, "ring preview decline: call instance=$buttonInstance is not ringing for the AI — nothing declined")
            return false
        }
        val ok = rejectRingingCall(target = target, byOwner = true) {
            Log.i(TAG, "ring preview: call declined by the owner on the retry instance=$target")
            ownerDeclinedRing()
        }
        if (ok) ownerDeclinedRing()
        Log.i(TAG, "ring preview: owner decline instance=$target ok=$ok${if (ok) "" else " — the AI answers as planned"}")
        return ok
    }

    /** The owner's decline went out: the AI does not answer, the agent drops its warmed-up session. */
    private fun ownerDeclinedRing() {
        answerJob?.cancel()
        answerJob = null
        answerRetryJob?.cancel()
        answerRetryJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        answerScheduled = false
        liveAnswerRetry = NO_CALL_INSTANCE
        ringGivenUp = true
        answerRejected = true
        ownerHandlingCallFlag = true
        offhookWithoutAi = true
        sendIncomingCancel(CANCEL_REJECTED)
    }

    /**
     * Ring preview "Answer": the owner picks up the call that rang for the AI, at once. True when
     * it was picked up. Not ringing for the AI: nothing changes, the AI answers as planned. The
     * pick-up itself failed: the AI's answer is already called off, so the call stays the owner's
     * and the next "Answer" or "Decline" on it is taken ([liveAnswerRetry]); the agent hears
     * `owner_answered` only once the call is picked up (or the usual cancel when it ends ringing).
     */
    private fun performLiveAnswer(buttonInstance: Long): Boolean {
        val target = ringingTargetFor(buttonInstance.takeIf { it != NO_CALL_INSTANCE } ?: SilentInCallService.ringingCallInstanceId())
        if (target == NO_CALL_INSTANCE || !ringsForPreview(target)) {
            Log.i(TAG, "ring preview answer: call instance=$buttonInstance is not ringing for the AI — nothing answered")
            return false
        }
        activeTakeoverCaller = SilentInCallService.ringingCallInfo()?.callerId.orEmpty().ifBlank { currentCallerId() }
        activeTakeoverCallerName = LiveCallHub.state()?.callerName.orEmpty()
        activeUrgentReason = ""
        val ok = performWhitelistAnswer(target, openUiOnlyIfAnswered = true)
        if (ok) {
            liveAnswerRetry = NO_CALL_INSTANCE
            sendIncomingCancel(CANCEL_OWNER_ANSWERED)
        } else {
            liveAnswerRetry = target
        }
        Log.i(TAG, "ring preview: owner answer instance=$target ok=$ok")
        return ok
    }

    /** Call [target] rings for the ring preview: the AI's answer is planned, or the owner's pick-up of it just failed. */
    private fun ringsForPreview(target: Long): Boolean =
        answerScheduled || (target != NO_CALL_INSTANCE && target == liveAnswerRetry)

    /**
     * Decline the ringing call: the in-call service first, then Telecom's endCall, and once more
     * after [REJECT_RETRY_MS] while it still rings. Agent `answer_plan` `reject`: IDLE then sends
     * `incoming_cancel`. [target]: that call only (0 = the call that rings). [byOwner]: the owner's
     * own decline (ring preview), which may decline an emergency service calling back.
     * [onLateDecline] runs when only the retry went out. True when the first try went out.
     */
    private fun rejectRingingCall(
        retryOnFail: Boolean = true,
        target: Long = NO_CALL_INSTANCE,
        byOwner: Boolean = false,
        onLateDecline: (() -> Unit)? = null,
    ): Boolean {
        if (!aiMayTouchOwnersOnly(SilentInCallService.ringingCallIsOwnersOnly(), byOwner)) {
            Log.w(TAG, "answer_plan reject ignored: an emergency service calls back (the owner's call)")
            return false
        }
        var ok = SilentInCallService.rejectRinging(byOwner = byOwner, instanceId = target)
        // endCall declines whatever rings: for one call only while it is surely that call.
        if (!ok && (target == NO_CALL_INSTANCE || SilentInCallService.isOnlyRingingCall(target) != false)) {
            try {
                val telecom = getSystemService(TELECOM_SERVICE) as TelecomManager
                @Suppress("DEPRECATION")
                ok = telecom.endCall()
            } catch (e: Exception) {
                Log.w(TAG, "endCall for reject failed: ${e.message}")
            }
        }
        Log.i(TAG, "${if (byOwner) "owner decline" else "answer_plan reject"}: ringing call declined ok=$ok (not answered)")
        if (!ok) {
            if (!byOwner) {
                sendControlOrQueue(
                    org.json.JSONObject()
                        .put("type", "reject_failed")
                        .put("serial", deviceSerial()),
                )
            }
            if (retryOnFail) {
                mainHandler.postDelayed(
                    {
                        if (!callActive && effectiveCallState() == TelephonyManager.CALL_STATE_RINGING &&
                            (target == NO_CALL_INSTANCE || stillRingsForAnswer(target)) &&
                            rejectRingingCall(retryOnFail = false, target = target, byOwner = byOwner)
                        ) {
                            onLateDecline?.invoke()
                        }
                    },
                    REJECT_RETRY_MS,
                )
            }
        }
        return ok
    }

    /**
     * Number and SIM of the call that rings, from SilentInCallService (waits until
     * [deadline] for its onCallAdded). Without it: the stored values, which a new call
     * cleared first, so they never belong to the previous call.
     */
    private suspend fun awaitRingingCallDetails(deadline: Long): AgentCallDetails {
        while (true) {
            SilentInCallService.ringingCallInfo()?.let { info ->
                return AgentCallDetails(info.callerId, info.simCountry, info.simSubId, info.instanceId)
            }
            if (SystemClock.elapsedRealtime() >= deadline) break
            delay(CALL_INFO_POLL_MS)
        }
        Log.w(TAG, "ringing call's number/SIM not known within ${CALL_INFO_WAIT_MS}ms — using the stored values")
        return storedCallDetails()
    }

    /** Number and SIM of call [instanceId] (0 = the selected call); stored values without InCallService. */
    private fun callDetailsFor(instanceId: Long): AgentCallDetails {
        val info = SilentInCallService.callInfo(instanceId) ?: return storedCallDetails()
        return AgentCallDetails(info.callerId, info.simCountry, info.simSubId)
    }

    private fun storedCallDetails(): AgentCallDetails =
        AgentCallDetails(Prefs.lastCallerId(this), Prefs.lastSimCountry(this), Prefs.lastSimSubId(this))

    /**
     * A number from SilentInCallService or screening must belong to the call that is up,
     * not to a second (waiting) call nor to a call that already ended: with an instance it
     * must be a live call and the selected one; without one (screening) no call may be
     * established.
     */
    private fun acceptsCallerIdFor(instanceId: Long): Boolean {
        if (instanceId != NO_CALL_INSTANCE) {
            if (SilentInCallService.isLiveCallInstance(instanceId) != true) return false
            val selected = SilentInCallService.currentActiveCallInstanceId()
            return selected == NO_CALL_INSTANCE || selected == instanceId
        }
        return SilentInCallService.hasEstablishedCall() != true
    }

    /** SilentInCallService rejected a second call during a call: tell the agent. */
    private fun sendCallWaitingRejected(callerId: String, simCountry: String, simSubId: Int?) {
        val msg = org.json.JSONObject()
            .put("type", "call_waiting_rejected")
            .put("serial", deviceSerial())
            .put("caller_id", callerId)
            .put("sim_country", simCountry)
        simSubId?.let { msg.put("sim_sub_id", it) }
        sendControlOrQueue(msg)
        Log.i(TAG, "call_waiting_rejected caller_len=${callerId.length} sim_sub_id=${simSubId ?: "?"}")
    }

    /** Send on the control connection now, or after its next hello when it is closed. */
    private fun sendControlOrQueue(msg: org.json.JSONObject) {
        val client = controlClient
        if (client != null && client.isOpen()) {
            client.sendJson(msg)
            return
        }
        while (pendingControlJson.size >= MAX_PENDING_CONTROL_MESSAGES) pendingControlJson.poll()
        pendingControlJson.offer(msg)
        Log.i(TAG, "control connection closed — ${msg.optString("type")} queued until it is back")
    }

    private fun flushPendingControl() {
        val client = controlClient ?: return
        if (!client.isOpen()) return
        while (true) {
            val msg = pendingControlJson.poll() ?: break
            client.sendJson(msg)
            Log.i(TAG, "queued ${msg.optString("type")} sent")
        }
    }

    /**
     * The call ended while it rang (never answered by the AI): the agent drops the AI session it
     * warmed up and closes the ring preview. [reason]: one of `caller_hangup`, `rejected`,
     * `owner_answered`, `error` (the agent reads anything else as `caller_hangup`).
     */
    private fun sendIncomingCancel(reason: String) {
        sendControlOrQueue(
            org.json.JSONObject()
                .put("type", "incoming_cancel")
                .put("serial", deviceSerial())
                .put("reason", reason),
        )
        Log.i(TAG, "incoming_cancel sent (ended before answer) reason=$reason")
    }

    /**
     * Poll the CONTROL_IDLE WebSocket until it is open (agent reachable) or timeout.
     * Does not open media/hello — so the agent will not start talking while still ringing.
     */
    private suspend fun waitForAgentControlReady(timeoutMs: Long): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        startControlClient()
        var attemptedReconnect = false
        while (System.currentTimeMillis() < deadline) {
            if (callActive) return false
            val c = controlClient
            if (c != null && c.isOpen()) {
                Log.i(TAG, "agent CONTROL_IDLE is open")
                return true
            }
            if (!attemptedReconnect && System.currentTimeMillis() > deadline - timeoutMs + 1500) {
                attemptedReconnect = true
                Log.i(TAG, "CONTROL_IDLE not open — force reconnect")
                stopControlClient()
                startControlClient()
            }
            delay(150)
        }
        return controlClient?.isOpen() == true
    }

    private fun startCallSession(
        smoke: Boolean,
        callInstanceId: Long = currentCallInstanceForTelephony(),
    ) {
        // Same PSTN call (duplicate ACTIVE/OFFHOOK/watchdog, or 0→real instance
        // bind): keep the live BridgeClient. Do not endCallSession+hello again.
        if (!smoke) {
            val current = mediaCallInstance.get()
            val hasSameSession = synchronized(sessionOwnershipLock) {
                (callActive || bridge != null || injector != null) &&
                    isSamePstnCall(current, callInstanceId)
            }
            if (hasSameSession) {
                if (callInstanceId != NO_CALL_INSTANCE && current != callInstanceId) {
                    mediaCallInstance.set(callInstanceId)
                }
                Log.i(
                    TAG,
                    "startCallSession: keep existing media WS (session-dedup) instance=$current",
                )
                return
            }
        }
        // Rapid re-call: always tear down prior session first (race was leaving
        // callActive=true / dead injector → bridge connects but remote hears silence).
        val hasPreviousSession = synchronized(sessionOwnershipLock) {
            callActive || bridge != null || injector != null
        }
        if (hasPreviousSession) {
            Log.w(TAG, "startCallSession: forcing end of previous session (rapid re-call)")
            endCallSession()
        }
        // endCallSession invalidates ownership immediately, but native release may
        // still be inside a blocking write. Wait on IO before opening a replacement track.
        val previousInjectorStop = synchronized(sessionOwnershipLock) { injectorStopFuture }
        val generation = synchronized(sessionOwnershipLock) {
            val next = sessionGeneration.incrementAndGet()
            mediaCallInstance.set(callInstanceId)
            callActive = true
            callStartedAtMs = System.currentTimeMillis()
            liveAlerted = false
            VerdictBanner.begin()
            localWaitPlayedThisCall = false
            dropAgentPcm = false
            next
        }
        updateNotification(getString(R.string.notification_text_in_call))
        val newSessionJob = scope.launch(start = CoroutineStart.LAZY) {
            previousInjectorStop?.let { stopFuture ->
                try {
                    stopFuture.get()
                    Log.i(TAG, "previous injector teardown complete before new session")
                } catch (e: Exception) {
                    Log.w(TAG, "previous injector teardown wait failed: ${e.message}")
                }
            }
            // Ring already pre-warmed inject; short settle then open path for ~1s-to-audio.
            if (!smoke) {
                delay(OFFHOOK_SETTLE_MS)
            }
            if (!isSessionCurrent(generation, callInstanceId)) return@launch

            audioGuard?.applyHardMute()
            audioGuard?.startHoldLoop()

            val serial = deviceSerial()
            val details = callDetailsFor(callInstanceId)

            // Parallel: TYPE_TELEPHONY inject + media WS hello (was serial → +0.5–2s).
            val inj = UplinkInjectorFactory.create(
                this@CallAudioService,
                onUnavailableOnce = {
                    if (isSessionCurrent(generation, callInstanceId)) notifyUplinkMissing()
                },
                requireInCallMode = !smoke,
                onHealthReport = { report -> sendUplinkHealth(report) },
                isCallConnected = { SilentInCallService.hasAnsweredCall() },
            )
            if (!mutateCurrentSession(generation, callInstanceId) { injector = inj }) {
                inj.stop()
                return@launch
            }
            val injectJob = async {
                if (!isSessionCurrent(generation, callInstanceId)) return@async false
                // AudioManager calls inside start() can block while audioserver recovers.
                // Never hold sessionOwnershipLock across that Binder boundary.
                var startOk = inj.start()
                if (!isSessionCurrent(generation, callInstanceId)) {
                    inj.stop()
                    return@async false
                }
                audioGuard?.applyHardMute()
                if (!startOk && !smoke) {
                    for (attempt in 1..4) {
                        delay(80L * attempt)
                        if (!isSessionCurrent(generation, callInstanceId)) return@async false
                        inj.stop()
                        if (!isSessionCurrent(generation, callInstanceId)) return@async false
                        val retryStarted = inj.start()
                        if (!isSessionCurrent(generation, callInstanceId)) {
                            inj.stop()
                            return@async false
                        }
                        if (retryStarted) {
                            startOk = true
                            break
                        }
                        audioGuard?.applyHardMute()
                        Log.i(TAG, "uplink injector retry#$attempt")
                    }
                }
                startOk
            }

            val mediaCandidates = Prefs.connectionCandidates(this@CallAudioService)
            val mediaKey = Prefs.linkKey(this@CallAudioService)
            val client = BridgeClient(
                // The address the control connection got through on (USB or Wi-Fi); without a
                // link key, a pinned one rather than an unchecked USB one.
                url = PhoneLinkAuth.mediaUrl(
                    AgentControlClient.activeUrl(mediaCandidates),
                    mediaCandidates,
                    BuildConfig.STANDALONE || PhoneLinkAuth.normalizeKey(mediaKey) != null,
                ),
                candidates = mediaCandidates,
                onBinary = { pcm ->
                    if (!isSessionCurrent(generation, callInstanceId)) return@BridgeClient
                    if (BuildConfig.STANDALONE && ownerHandlingCallFlag) return@BridgeClient
                    // Never inject agent audio during local menu/wait (double-play root cause).
                    if (localMenuPlaying || localWaitPlaying || dropAgentPcm) return@BridgeClient
                    inj.writePcm(pcm)
                },
                onText = { msg -> handleBridgeText(msg, generation, callInstanceId, inj) },
                // No copy of the AI's voice is kept on the phone (it was never deleted).
                pcmDumpDir = null,
                onDisconnected = { reason -> onMediaConnectionLost(generation, callInstanceId, smoke, reason) },
                linkKey = mediaKey,
            )
            if (!mutateCurrentSession(generation, callInstanceId) {
                    bridge = client
                    val direction = if (smoke) BridgeClient.HELLO_DIRECTION_INCOMING else helloDirection
                    val callId = if (smoke) "" else helloCallId
                    client.connect(
                        serial = serial,
                        callerId = details.callerId,
                        sampleRate = BuildConfig.SAMPLE_RATE,
                        simCountry = details.simCountry,
                        simSubId = details.simSubId,
                        direction = direction,
                        callId = callId,
                    )
                }
            ) {
                client.close()
                inj.stop()
                return@launch
            }
            // Hello starts while ownership is held so teardown cannot close then be
            // followed by a stale connect that resurrects the prior session.
            val startOk = injectJob.await()
            if (!isSessionCurrent(generation, callInstanceId)) {
                client.close()
                inj.stop()
                return@launch
            }
            Log.i(
                TAG,
                "uplink injector workerStarted=$startOk routeReady=${inj.isRouteReady()} " +
                    "available=${inj.isAvailable()} smoke=$smoke " +
                    "backend=${inj.javaClass.simpleName} (parallel with bridge hello)",
            )
            scope.launch {
                val ready = inj.awaitRouteReady(1_500)
                if (!isSessionCurrent(generation, callInstanceId)) return@launch
                Log.i(TAG, "uplink route watchdog ready=$ready generation=$generation")
                if (!ready) notifyUplinkMissing()
            }
            if (!inj.isAvailable() && isSessionCurrent(generation, callInstanceId)) {
                Log.e(TAG, "TYPE_TELEPHONY absent — bridge still opens; inject may stay silent")
                notifyUplinkMissing()
            }
            Log.i(TAG, "bridge connecting smoke=$smoke injectStartOk=$startOk localMenu=${BuildConfig.LOCAL_MENU_ENABLED}")

            // Optional phone-local greeting (OFF by default — the agent streams audio over the WebSocket).
            if (!smoke && BuildConfig.LOCAL_MENU_ENABLED) {
                val newLocalMenuJob = scope.launch(start = CoroutineStart.LAZY) {
                    delay(LOCAL_MENU_DELAY_MS)
                    if (!isSessionCurrent(generation, callInstanceId)) return@launch
                    val ready = inj.awaitRouteReady(2500)
                    if (!isSessionCurrent(generation, callInstanceId)) return@launch
                    Log.i(TAG, "menu routeReady=$ready — start local menu")
                    val pcm = LocalMenuPlayer.loadMenuPcm(this@CallAudioService)
                    if (!isSessionCurrent(generation, callInstanceId)) return@launch
                    if (pcm.isEmpty()) {
                        Log.e(TAG, "local menu asset empty — agent fallback")
                        client.sendJson(
                            org.json.JSONObject()
                                .put("type", "local_menu_failed")
                                .put("serial", serial)
                                .put("reason", "asset_empty"),
                        )
                        return@launch
                    }
                    if (!isSessionCurrent(generation, callInstanceId)) return@launch
                    if (!mutateCurrentSession(generation, callInstanceId) {
                            localMenuPlaying = true
                        }
                    ) return@launch
                    client.sendJson(
                        org.json.JSONObject()
                            .put("type", "local_menu_started")
                            .put("serial", serial)
                            .put("pcm_bytes", pcm.size)
                            .put("hour", LocalMenuPlayer.taipeiHour()),
                    )
                    try {
                        LocalMenuPlayer.playInto(
                            inj,
                            pcm,
                            { !isSessionCurrent(generation, callInstanceId) || !localMenuPlaying },
                            "menu",
                        )
                    } finally {
                        if (isSessionCurrent(generation, callInstanceId)) {
                            mutateCurrentSession(generation, callInstanceId) {
                                localMenuPlaying = false
                            }
                            client.sendJson(
                                org.json.JSONObject()
                                    .put("type", "local_menu_done")
                                    .put("serial", serial),
                            )
                        }
                    }
                    Log.i(TAG, "local menu done serial=$serial")
                }
                val menuInstalled = mutateCurrentSession(generation, callInstanceId) {
                    localMenuJob?.cancel()
                    localMenuJob = newLocalMenuJob
                }
                if (menuInstalled) {
                    newLocalMenuJob.start()
                } else {
                    newLocalMenuJob.cancel()
                }
            }

            val newCaptureJob = scope.launch(start = CoroutineStart.LAZY) {
                // Mic mute is intentional for local uplink; VOICE_DOWNLINK/VOICE_CALL
                // must still produce remote PCM for the agent's VAD. Do not unmute mic.
                audioGuard?.applyHardMute()
                val capture = VoiceCallCapture(BuildConfig.SAMPLE_RATE)
                try {
                    capture.open()
                    Log.i(
                        TAG,
                        "downlink capture open source=${capture.activeSourceName()} " +
                            "micMute=true (downlink must stay live)",
                    )
                    val buf = ByteArray(capture.frameBytes)
                    var sent = 0L
                    while (isActive && isSessionCurrent(generation, callInstanceId)) {
                        if (BuildConfig.STANDALONE && ownerHandlingCallFlag) break
                        val n = capture.read(buf)
                        if (n > 0 && isSessionCurrent(generation, callInstanceId)) {
                            client.sendPcm(buf.copyOf(n))
                            sent++
                            // Continuous PCM after answer even if near-silent (the agent has a timeout fallback).
                            if (sent == 1L || sent % 50L == 0L) {
                                Log.i(TAG, "downlink framesSent=$sent ${capture.statsSummary()}")
                            }
                        }
                    }
                    Log.i(TAG, "downlink capture loop end framesSent=$sent ${capture.statsSummary()}")
                } catch (e: Exception) {
                    Log.e(TAG, "capture failed: ${e.message}", e)
                } finally {
                    capture.close()
                }
            }
            val captureInstalled = mutateCurrentSession(generation, callInstanceId) {
                captureJob?.cancel()
                captureJob = newCaptureJob
            }
            if (captureInstalled) {
                newCaptureJob.start()
            } else {
                newCaptureJob.cancel()
            }
        }
        val sessionInstalled = mutateCurrentSession(generation, callInstanceId) {
            sessionJob?.cancel()
            sessionJob = newSessionJob
        }
        if (sessionInstalled) {
            newSessionJob.start()
        } else {
            newSessionJob.cancel()
        }
    }

    private fun startControlClient() {
        if (controlClient != null) return
        val client = AgentControlClient(
            candidates = { Prefs.connectionCandidates(this) },
            onCommand = { obj -> handleControlCommand(obj) },
            isBusy = { isCallBusy() },
            describe = { hello ->
                val busy = isCallBusy()
                reportedInCall = busy
                hello.put("phone_mode", Prefs.phoneMode(this))
                hello.put("in_call", busy)
                hello.put("audio_fit", UplinkTuneStore.fit(this).id)
                putCalendar(hello)
                // The agent sends console_url and agent_version again after this hello.
                Prefs.setConsoleUrl(this, null)
                Prefs.setAgentVersion(this, null)
            },
            sims = { SimList.read(this) },
            onOpened = {
                // The mode the phone really ended up in, and a result lost with a restart.
                sendStatus()
                flushUnreportedResult()
                flushPendingControl()
                // Text message results the agent may have missed while disconnected.
                smsSender?.replay()
                PhoneCalendar.replay { msg -> controlClient?.sendJson(msg) }
                refreshCalendarSoon()
            },
            linkKey = { Prefs.linkKey(this) },
        )
        controlClient = client
        client.connect(deviceSerial())
        Log.i(
            TAG,
            "control client started urls=${Prefs.connectionCandidates(this).map { Prefs.redactUrl(it) }}",
        )
    }

    private fun stopControlClient() {
        controlClient?.close()
        controlClient = null
    }

    /**
     * The link key from Bageo's start of this service ([PhoneLinkAuth]): kept in
     * device-protected storage; a new one restarts the control connection with the check
     * (not during a call: the next reconnect uses it).
     */
    private fun onLinkKey(raw: String) {
        if (BuildConfig.STANDALONE) return
        if (!Prefs.setLinkKey(this, raw)) return
        Log.i(TAG, "link key from Bageo stored")
        if (!isCallBusy()) controlClient?.reconnectNow()
    }

    /** Country (ISO, lowercase) of the SIM [subId], else of the default SIM; "" when unknown. */
    private fun simCountryFor(subId: Int?): String = try {
        val tm = getSystemService(TelephonyManager::class.java)
        val t = if (subId != null) tm?.createForSubscriptionId(subId) else tm
        t?.simCountryIso.orEmpty().trim().lowercase()
    } catch (_: Exception) {
        ""
    }

    /**
     * `uplink_fit` from Bageo: the owner said the caller did not hear the AI. The state
     * becomes problem and the next call starts with the next profile; the answer carries
     * the stored state.
     */
    private fun handleUplinkFit(obj: org.json.JSONObject) {
        val wanted = AudioFit.parse(obj.optString("audio_fit"))
        val fit = if (wanted == AudioFit.PROBLEM) {
            UplinkTuneStore.markOwnerProblem(this)
        } else {
            UplinkTuneStore.fit(this)
        }
        Log.i(TAG, "uplink_fit asked=${wanted?.id ?: "?"} stored=${fit.id}")
        sendControlOrQueue(
            org.json.JSONObject()
                .put("type", "uplink_fit_result")
                .put("id", obj.optString("id"))
                .put("serial", deviceSerial())
                .put("audio_fit", fit.id),
        )
    }

    /** `uplink_health`: one call's measurement of the AI voice track, for Bageo's log. */
    private fun sendUplinkHealth(r: UplinkHealthReport) {
        fun ints(values: List<Int>) = org.json.JSONArray().also { a -> values.forEach { a.put(it) } }
        val msg = org.json.JSONObject()
            .put("type", "uplink_health")
            .put("serial", deviceSerial())
            .put("start_profile", r.startProfile.id)
            .put("final_profile", r.finalProfile.id)
            .put("start_source", r.source.id)
            .put("track_rate", r.trackRate)
            .put("channels", r.channels)
            .put("buffer_ms", r.bufferMs)
            .put("lost_ms", r.lostMs)
            .put("loss_events", r.lossEvents)
            .put("rebuilds", r.rebuilds)
            .put("write_errors", r.writeErrors)
            .put("underruns", r.underruns)
            .put("switches", r.switches)
            .put("restarts", r.restarts)
            .put("cooldowns", r.cooldowns)
            .put("final_clean", r.finalClean)
            .put("measure_only", r.measureOnly)
            .put("audio_ms", r.audioMs)
            .put("live", r.live)
            .put("audio_fit", r.fit.id)
            .put("manufacturer", android.os.Build.MANUFACTURER.orEmpty())
            .put("model", android.os.Build.MODEL.orEmpty())
            .put("android", android.os.Build.VERSION.RELEASE.orEmpty())
            .put("sdk", android.os.Build.VERSION.SDK_INT)
            .put(
                "caps",
                org.json.JSONObject()
                    .put("sample_rates", ints(r.caps.sampleRates))
                    .put("channel_counts", ints(r.caps.channelCounts))
                    .put("channel_masks", ints(r.caps.channelMasks))
                    .put("encodings", ints(r.caps.encodings)),
            )
        r.reason?.let { msg.put("reason", it) }
        if (android.os.Build.VERSION.SDK_INT >= 31) {
            msg.put("soc_manufacturer", android.os.Build.SOC_MANUFACTURER.orEmpty())
            msg.put("soc_model", android.os.Build.SOC_MODEL.orEmpty())
        } else {
            msg.put("hardware", android.os.Build.HARDWARE.orEmpty())
        }
        sendControlOrQueue(msg)
    }

    /** Idle control WS + in-call bridge WS both route agent JSON here for dial commands. */
    private fun handleControlCommand(obj: org.json.JSONObject) {
        when (obj.optString("type")) {
            "place_call" -> handlePlaceCall(obj)
            "blocklist_sync" -> handleBlocklistSync(obj)
            "answer_plan" -> {
                val plan = AnswerPlan(
                    delayMs = obj.optLong("delay_ms", DEFAULT_ANSWER_RING_MS),
                    reject = obj.optBoolean("reject", false),
                    ownerPickup = obj.optBoolean("owner_pickup", false),
                    callerName = obj.optString("caller_name", ""),
                    reason = obj.optString("reason", ""),
                )
                Log.i(
                    TAG,
                    "answer_plan delay_ms=${plan.delayMs} reject=${plan.reject} owner_pickup=${plan.ownerPickup} prewarm=${obj.optBoolean("prewarm")}",
                )
                // A reject that arrives after the plan wait still counts while the call rings.
                if (plan.reject && answerScheduled && !callActive) answerRejected = true
                val waiting = pendingAnswerPlan
                if (waiting != null) {
                    waiting.complete(plan)
                } else if (BuildConfig.STANDALONE && plan.ownerPickup && answerScheduled && !callActive &&
                    !ownerHandlingCallFlag
                ) {
                    if (answerIssuedFor != null) {
                        // This app has already answered for the AI: the call must not turn
                        // into the owner's with an open microphone while nobody picked it
                        // up. The AI keeps it; the call notification offers "take over".
                        Log.i(TAG, "late answer_plan owner_pickup after the answer went out — the AI keeps the call")
                    } else {
                        // Before the answer went out: the answer path rings the owner instead.
                        ownerHandlingCallFlag = true
                        offhookWithoutAi = true
                        activeTakeoverCallerName = plan.callerName
                        activeUrgentReason = plan.reason
                        Log.i(TAG, "late answer_plan owner_pickup — the call goes to the owner")
                    }
                }
            }
            "set_mode" -> handleSetMode(obj)
            "uplink_fit" -> handleUplinkFit(obj)
            "live_event", "ui_labels" -> LiveCallHub.onAgentFrame(this, obj)
            "send_sms" -> {
                if (remindUntil > 0L) mainHandler.post { if (remindUntil > 0L) keepRemindLink() }
                smsSender?.handle(obj)
            }
            // Not queued when the connection is down: replay() covers what has to arrive.
            "calendar_request" -> PhoneCalendar.handle(this, obj) { msg ->
                controlClient?.sendJson(msg)
                // The request may have found a permission or the calendar gone.
                refreshCalendarSoon()
            }
            "local_notice" -> if (BuildConfig.STANDALONE && LocalNotices.show(this, obj)) {
                // Posted just now, not a replay: tell the agent this question reached the phone.
                LocalNotices.shownFields(obj.optString("notice_id"))?.let { fields ->
                    val msg = org.json.JSONObject()
                    fields.forEach { (key, value) -> msg.put(key, value) }
                    sendControlOrQueue(msg)
                }
            }
            "call_verdict" -> {
                val id = obj.optString("call_id")
                val tag = obj.optString("tag").ifEmpty {
                    VerdictBanner.tagOf(
                        obj.optString("kind"),
                        obj.optString("source"),
                        obj.optString("typology"),
                        obj.optBoolean("released"),
                    )
                }
                if (!VerdictBanner.offer(id, tag, callActive, LiveCallHub.state()?.recordId)) {
                    Log.i(TAG, "call_verdict for another call dropped")
                } else {
                    if (obj.has("label")) {
                        val label = obj.optString("label")
                        // Closed on another screen: hide here too. A later scam still shows once more.
                        if (label.isEmpty() && tag.isNotEmpty()) VerdictBanner.dismiss(id, tag)
                        emitLabel(id, label)
                        LiveCallHub.refresh()
                    }
                    if (BuildConfig.STANDALONE) alertScamInCall(id, obj)
                }
            }
            "agent_info" -> {
                Prefs.setConsoleUrl(this, obj.optString("console_url"))
                Prefs.setAgentVersion(this, obj.optString("agent_version"))
                // `wifi` missing (older agent): keep the stored addresses. `urls` empty: forget them.
                val urls = obj.optJSONObject("wifi")?.optJSONArray("urls")
                Prefs.applyAgentWifi(this, urls?.let { a -> (0 until a.length()).map { a.optString(it) } })
                Log.i(
                    TAG,
                    "agent_info console_url_set=${Prefs.consoleUrl(this) != null} agent_version=${Prefs.agentVersion(this) ?: ""} wifi_field=${urls != null} wifi_paired=${Prefs.wifiUrls(this).isNotEmpty()}",
                )
            }
            else -> Log.i(TAG, "control cmd type=${obj.optString("type")}")
        }
    }

    /** Agent `set_mode` (web console): switch, then answer with `set_mode_result`. */
    private fun handleSetMode(obj: org.json.JSONObject) {
        // The id also names the root script's run, so a result lost with an app
        // restart can still be sent later (see flushUnreportedResult).
        val id = PhoneModeManager.safeId(obj.optString("id"))
        val mode = obj.optString("mode").trim()
        Log.i(TAG, "set_mode from agent mode=$mode id=$id")
        val runId = id.ifEmpty { PhoneModeManager.newLocalId() }
        PhoneModeManager.requestSwitch(this, mode, callBusy = isCallBusy(), id = runId) { result ->
            sendModeResult(id, result.ok, result.mode, result.error)
        }
    }

    private fun sendModeResult(id: String, ok: Boolean, mode: String, error: String) {
        if (id.isEmpty()) return
        val client = controlClient
        if (client == null || !client.isOpen()) {
            // Not connected right now: send it after the next hello.
            unreportedResult.set(PhoneModeManager.ApplyLog(id, mode, true, if (ok) "" else error.ifEmpty { "failed" }))
            return
        }
        client.sendJson(
            org.json.JSONObject()
                .put("type", "set_mode_result")
                .put("id", id)
                .put("ok", ok)
                .put("mode", mode)
                .put("error", error),
        )
        Prefs.setReportedApplyId(this, id)
    }

    /** Send the result found at start-up once the control connection is open. */
    private fun flushUnreportedResult() {
        if (controlClient?.isOpen() != true) return
        val log = unreportedResult.getAndSet(null) ?: return
        Log.i(TAG, "sending the result of switch id=${log.id} found at start-up ok=${log.ok}")
        sendModeResult(log.id, log.ok, Prefs.phoneMode(this), log.error)
    }

    /** Main thread: the phone mode was (re)applied by [PhoneModeManager]. */
    private fun onPhoneModeChanged(mode: String) {
        Log.i(TAG, "phone mode now $mode")
        if (mode == Prefs.PHONE_MODE_AI) {
            armWatcher()
            sendStatus()
        } else {
            callStateWatchdogJob?.cancel()
            callStateWatchdogJob = null
            answerJob?.cancel()
            answerJob = null
            answerRetryJob?.cancel()
            answerRetryJob = null
            answerScheduled = false
            lastRingingSignalAt = 0L
            audioGuard?.stopHoldLoop()
            audioGuard?.restore()
            try {
                (getSystemService(AUDIO_SERVICE) as android.media.AudioManager).isMicrophoneMute = false
            } catch (_: Exception) {
            }
            sendStatus(inCall = false)
            if (BuildConfig.STANDALONE) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID)
                if (!consoleLinkWanted()) {
                    unregisterPhoneCallbacks()
                    stopControlClient()
                    stopSelf()
                    return
                }
                // The console is on screen: keep the connection for AI calls and text replies.
                openConsoleLink()
            }
            updateNotification()
        }
    }

    private val emergencyPauseOver = Runnable {
        Log.i(TAG, "emergency call pause over: the AI may dial again")
        sendStatus()
        scheduleEmergencyPauseEnd()
    }

    /**
     * Main thread: tell the agent when the emergency call pause ends (or was ended), so a
     * call it held back (an errand, a call-back) is dialed then.
     */
    private fun scheduleEmergencyPauseEnd() {
        mainHandler.removeCallbacks(emergencyPauseOver)
        val ends = if (BuildConfig.STANDALONE) EmergencyPause.endsAt(this) else null
        if (ends != null) {
            mainHandler.postDelayed(emergencyPauseOver, (ends - System.currentTimeMillis()).coerceAtLeast(0L) + 1_000L)
        }
    }

    /** A call rings or is active on this phone (in either mode). */
    private fun isCallBusy(): Boolean {
        if (callActive || answerScheduled) return true
        val state = effectiveCallState()
        return state != null && state != TelephonyManager.CALL_STATE_IDLE
    }

    private fun reportCallState(inCall: Boolean) {
        if (reportedInCall == inCall) return
        reportedInCall = inCall
        sendStatus(inCall)
    }

    private var simListener: SubscriptionManager.OnSubscriptionsChangedListener? = null
    private var lastSims: String? = null
    private val simChangedReport = Runnable {
        val now = try {
            SimList.read(this)?.toString()
        } catch (e: Exception) {
            null
        }
        if (now != null && now != lastSims) {
            lastSims = now
            Log.i(TAG, "SIM cards changed: reporting them to the agent")
            sendStatus()
        }
    }
    private val simRecheck = Runnable { simChangedReport.run() }

    /**
     * A SIM card put in, taken out or swapped while the phone stays connected: tell the
     * agent (a `status` with the new `sims` list) so the console and errands follow.
     * The system calls this several times while a card comes up, so wait a few seconds
     * and only send when the list really changed.
     * Also look again 1 and 3 minutes after start: at boot the module grants the
     * phone-number permission after this service is already up, so the first list
     * has no numbers.
     */
    private fun watchSimChanges() {
        val subs = getSystemService(SubscriptionManager::class.java) ?: return
        lastSims = try {
            SimList.read(this)?.toString()
        } catch (e: Exception) {
            null
        }
        mainHandler.postDelayed(simRecheck, 60_000)
        mainHandler.postDelayed(simRecheck, 180_000)
        val listener = object : SubscriptionManager.OnSubscriptionsChangedListener() {
            override fun onSubscriptionsChanged() {
                mainHandler.removeCallbacks(simChangedReport)
                mainHandler.postDelayed(simChangedReport, 5_000)
            }
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                subs.addOnSubscriptionsChangedListener(mainExecutor, listener)
            } else {
                @Suppress("DEPRECATION")
                subs.addOnSubscriptionsChangedListener(listener) // onCreate runs on the main looper
            }
            simListener = listener
        } catch (e: Exception) {
            Log.w(TAG, "cannot watch SIM changes: ${e.message}")
        }
    }

    private fun stopWatchingSimChanges() {
        mainHandler.removeCallbacks(simChangedReport)
        mainHandler.removeCallbacks(simRecheck)
        val listener = simListener ?: return
        simListener = null
        try {
            getSystemService(SubscriptionManager::class.java)?.removeOnSubscriptionsChangedListener(listener)
        } catch (_: Exception) {
        }
    }

    /**
     * `status` on the control connection: the phone mode and whether a call is on; during
     * the hour after an emergency call also when that pause ends (`emergency_pause_until`,
     * ms since 1970), as the AI does not dial before then.
     */
    private fun sendStatus(inCall: Boolean = isCallBusy()) {
        val status = org.json.JSONObject()
            .put("type", "status")
            .put("mode", Prefs.phoneMode(this))
            .put("in_call", inCall)
        if (BuildConfig.STANDALONE) EmergencyPause.endsAt(this)?.let { status.put("emergency_pause_until", it) }
        putCalendar(status)
        try {
            SimList.read(this)?.let { status.put("sims", it) }
        } catch (e: Exception) {
            Log.w(TAG, "status sims failed: ${e.message}")
        }
        controlClient?.sendJson(status)
    }

    /** `calendar`: what the phone's calendar allows; left out in the linked app. */
    private fun putCalendar(message: org.json.JSONObject) {
        PhoneCalendar.report(this)?.let { message.put("calendar", it) }
    }

    /** Never from a call: while one rings or is on, the look at the calendars waits. */
    private val calendarRefresh = object : Runnable {
        override fun run() {
            if (isCallBusy()) {
                mainHandler.postDelayed(this, CALENDAR_BUSY_WAIT_MS)
                return
            }
            PhoneCalendar.refresh(this@CallAudioService) {
                mainHandler.post { if (instance === this@CallAudioService) sendStatus() }
            }
        }
    }

    /** Any thread. */
    private fun refreshCalendarSoon() {
        mainHandler.removeCallbacks(calendarRefresh)
        mainHandler.post(calendarRefresh)
    }

    /**
     * Agent `blocklist_sync`: stored but unused (blocklist reject is disabled).
     * Missing `numbers` → no-op. Screening never rejects from this cache.
     */
    private fun handleBlocklistSync(obj: org.json.JSONObject) {
        val arr = obj.optJSONArray("numbers") ?: return
        val numbers = mutableListOf<String>()
        for (i in 0 until arr.length()) {
            val n = arr.optString(i).trim()
            if (n.isNotEmpty()) numbers.add(n)
        }
        Prefs.setBlocklist(this, numbers)
        Log.i(TAG, "blocklist_sync stored unused count=${numbers.size}")
    }

    private fun handlePlaceCall(obj: org.json.JSONObject) {
        val number = obj.optString("number").trim()
        val callId = obj.optString("call_id").trim()
        val taskId = obj.optString("task_id").trim()
        fun fail(reason: String, pauseUntil: Long? = null) {
            Log.w(TAG, "place_call failed reason=$reason call_id=$callId")
            val msg = org.json.JSONObject()
                .put("type", "place_call_failed")
                .put("call_id", callId)
                .put("task_id", taskId)
                .put("number", number)
                .put("reason", reason)
            pauseUntil?.let { msg.put("emergency_pause_until", it) }
            sendControlOrQueue(msg)
        }
        // Standalone normal phone with the console link up: the agent may dial (the AI talks
        // on the call); the phone stays a normal phone and nothing is muted.
        val normalPhoneLink = BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this) && consoleLinkWanted()
        if (!Prefs.isAiCallEnabled(this) && !normalPhoneLink) {
            // Connected for a reminder text only: the agent keeps its dial for later.
            if (remindUntil > 0L) {
                fail("busy")
                return
            }
            fail("ai_call_disabled")
            return
        }
        if (number.isEmpty() || callId.isEmpty()) {
            fail("missing number or call_id")
            return
        }
        // One call at a time: a callback dialed next to a call that rings or is up would
        // be mixed up with it (media session, mute state, call_end).
        if (isCallBusy()) {
            fail("busy")
            return
        }
        // Within an hour of the owner's emergency call the line stays free for the
        // callback: the agent's call waits until the pause is over (the phone says so in
        // `status`). Sent as the "a call came in" wait the agent already holds a dial for.
        val pauseUntil = if (BuildConfig.STANDALONE) EmergencyPause.endsAt(this) else null
        placeCallRefusalDuringPause(pauseUntil)?.let { reason ->
            Log.i(TAG, "place_call call_id=$callId waits: emergency call pause until=$pauseUntil")
            fail(reason, pauseUntil)
            return
        }
        val subId = SimSubscriptions.fromCommand(obj)
        // Never emergency, short, premium-rate or abroad-by-prefix numbers, whoever asks; a
        // number of another country than the SIM's only when Bageo says it may call abroad
        // (an errand's confirmed call abroad, a call-back number listed with its country code).
        DialRules.checkDial(number, simCountryFor(subId), obj.optBoolean("abroad_ok", false))?.let { why ->
            fail(why)
            return
        }
        anyCallBusy = true
        if (normalPhoneLink) {
            registerPhoneCallbacks()
            // A call is starting: keep the service running while it lasts.
            enterForeground()
        }
        wakeController?.onCallActive("place_call")
        Log.i(
            TAG,
            "place_call call_id=$callId task_id=$taskId number_len=${number.length} sub_id=${subId ?: "-"}",
        )
        setPendingOutbound(callId, number, taskId.ifEmpty { null })
        Prefs.setLastCallerId(this, number)
        val ok = OutboundCallHelper.placeCall(this, number, callId, subId)
        sendControlOrQueue(
            org.json.JSONObject()
                .put("type", if (ok) "place_call_ack" else "place_call_failed")
                .put("call_id", callId)
                .put("task_id", taskId)
                .put("number", number)
                .put(
                    "reason",
                    when {
                        ok -> ""
                        // The SIM the agent asked for is not in this phone: nothing was dialed.
                        subId != null && OutboundCallHelper.phoneAccountFor(this, subId) == null -> "sim_not_found"
                        else -> "dial_helper_failed"
                    },
                ),
        )
        if (!ok) {
            clearPendingOutbound(callId)
            if (normalPhoneLink) finishNormalPhoneAgentDial()
        }
    }

    /** Standalone normal phone: the agent's call did not start, so nothing keeps the link busy. */
    private fun finishNormalPhoneAgentDial() {
        if (callActive || effectiveCallState() != TelephonyManager.CALL_STATE_IDLE) return
        anyCallBusy = false
        updateNotification()
        scheduleConsoleLinkCheck()
    }

    /** Remember the agent's `place_call`; dropped if it does not reach DIALING/OFFHOOK in 30 s. */
    private fun setPendingOutbound(callId: String, number: String, taskId: String?) {
        val expiry = Runnable { expirePendingOutbound(callId) }
        val old = synchronized(sessionOwnershipLock) {
            pendingOutboundCallId = callId
            pendingOutboundNumber = number
            pendingOutboundTaskId = taskId
            pendingOutboundDialed = false
            agentCallbackPending = true
            pendingOutboundExpiry.also { pendingOutboundExpiry = expiry }
        }
        old?.let { mainHandler.removeCallbacks(it) }
        mainHandler.postDelayed(expiry, OUTBOUND_DIAL_TIMEOUT_MS)
        saveAgentDial()
    }

    /** Standalone: the agent's dial as it is now, kept for a restart of the app during the call ([CallStateStore]). */
    private fun saveAgentDial() {
        if (!BuildConfig.STANDALONE) return
        val dial = synchronized(sessionOwnershipLock) {
            pendingOutboundCallId?.let { id ->
                CallStateStore.AgentDial(id, pendingOutboundTaskId.orEmpty(), pendingOutboundDialed)
            }
        }
        // Kept with its call once the call is there (dialing or up); no number is kept.
        CallStateStore.setAgentDial(dial, if (dial?.dialed == true) SilentInCallService.currentCallKey() else null)
    }

    /**
     * The agent's dial read back after the app was restarted during its very call: the
     * call stays the AI's (muted, the AI reconnects) instead of counting as dialed by the owner.
     */
    private fun adoptRestoredDial(dial: CallStateStore.AgentDial) {
        val expiry = if (dial.dialed) null else Runnable { expirePendingOutbound(dial.callId) }
        synchronized(sessionOwnershipLock) {
            pendingOutboundCallId = dial.callId
            pendingOutboundNumber = null
            pendingOutboundTaskId = dial.taskId.ifEmpty { null }
            pendingOutboundDialed = dial.dialed
            agentCallbackPending = true
            pendingOutboundExpiry = expiry
        }
        expiry?.let { mainHandler.postDelayed(it, OUTBOUND_DIAL_TIMEOUT_MS) }
        Log.w(TAG, "agent dial call_id=${dial.callId} read back after a restart dialed=${dial.dialed}")
    }

    /**
     * A ring arrived before this `place_call` reached DIALING/OFFHOOK. Tell the agent
     * so it can dial again later; this ring is not that call.
     */
    private fun cancelPendingOutboundForIncoming() {
        val (callId, taskId, number) = synchronized(sessionOwnershipLock) {
            val id = pendingOutboundCallId ?: return
            if (pendingOutboundDialed) return
            Triple(id, pendingOutboundTaskId, pendingOutboundNumber)
        }
        clearPendingOutbound(callId)
        Log.i(TAG, "pending place_call cancelled for an incoming call call_id=$callId")
        sendControlOrQueue(
            org.json.JSONObject()
                .put("type", "place_call_failed")
                .put("call_id", callId)
                .put("task_id", taskId.orEmpty())
                .put("number", number.orEmpty())
                .put("reason", "incoming_call"),
        )
        if (BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this)) finishNormalPhoneAgentDial()
    }

    /** OFFHOOK that is not our dial: drop a place_call that never started, if one remains. */
    private fun dropUndialedPendingForIncoming() {
        if (shouldCancelPendingForRing(pendingOutboundCallId, pendingOutboundDialed)) {
            cancelPendingOutboundForIncoming()
        }
    }

    private fun prepareMediaHello(agentOutbound: Boolean) {
        if (agentOutbound) {
            helloDirection = BridgeClient.HELLO_DIRECTION_OUTBOUND
            helloCallId = pendingOutboundCallId.orEmpty()
        } else {
            helloDirection = BridgeClient.HELLO_DIRECTION_INCOMING
            helloCallId = ""
        }
    }

    private fun sendOutboundReady() {
        val outboundId = pendingOutboundCallId ?: return
        if (pendingOutboundDialed) return
        pendingOutboundDialed = true
        saveAgentDial()
        Log.i(
            TAG,
            "onOutboundReady call_id=$outboundId number_len=${pendingOutboundNumber?.length ?: 0}",
        )
        sendControlOrQueue(
            org.json.JSONObject()
                .put("type", "outbound_ready")
                .put("call_id", outboundId)
                .put("task_id", pendingOutboundTaskId.orEmpty())
                .put("number", pendingOutboundNumber.orEmpty()),
        )
    }

    /**
     * `Call.Details.getCallDirection()` as stored when the call was added.
     * Null when InCallService has not published it (or this Android has no such API).
     */
    private fun systemCallOutgoing(instanceId: Long): Boolean? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
        val info = SilentInCallService.callInfo(instanceId)
            ?: if (instanceId != NO_CALL_INSTANCE) SilentInCallService.callInfo(NO_CALL_INSTANCE) else null
        return info?.outgoing
    }

    private fun clearPendingOutbound(callId: String) {
        val old = synchronized(sessionOwnershipLock) {
            if (pendingOutboundCallId != callId) return
            pendingOutboundCallId = null
            pendingOutboundNumber = null
            pendingOutboundTaskId = null
            pendingOutboundDialed = false
            agentCallbackPending = false
            pendingOutboundExpiry.also { pendingOutboundExpiry = null }
        }
        old?.let { mainHandler.removeCallbacks(it) }
        saveAgentDial()
    }

    /** Otherwise the next call (even one dialed by hand) would be taken for the callback. */
    private fun expirePendingOutbound(callId: String) {
        val expired = synchronized(sessionOwnershipLock) {
            if (pendingOutboundCallId != callId || pendingOutboundDialed) return@synchronized false
            pendingOutboundCallId = null
            pendingOutboundNumber = null
            pendingOutboundTaskId = null
            agentCallbackPending = false
            pendingOutboundExpiry = null
            true
        }
        if (expired) {
            saveAgentDial()
            Log.w(
                TAG,
                "place_call call_id=$callId did not reach DIALING/OFFHOOK within ${OUTBOUND_DIAL_TIMEOUT_MS}ms — dropped",
            )
            if (BuildConfig.STANDALONE && !Prefs.isAiCallEnabled(this)) finishNormalPhoneAgentDial()
        }
    }

    private fun handleBridgeText(
        msg: String,
        generation: Long,
        callInstanceId: Long,
        inj: UplinkInjector,
    ) {
        if (!isSessionCurrent(generation, callInstanceId)) return
        try {
            val obj = org.json.JSONObject(msg)
            when (obj.optString("type")) {
                "place_call" -> {
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    handlePlaceCall(obj)
                }
                "add_call" -> {
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    handleAddCall(obj, callInstanceId)
                }
                "add_call_abort" -> {
                    val id = obj.optString("id").trim()
                    Log.i(TAG, "add_call_abort received id=$id")
                    mainHandler.post { SilentInCallService.abortAddCall(id) }
                }
                "tts_start" -> {
                    val source = obj.optString("source")
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    // AI Live audio — never block.
                    if (source == "gemini_live_tts" || source.startsWith("gemini_live")) {
                        if (!mutateCurrentSession(generation, callInstanceId) {
                                dropAgentPcm = false
                                localWaitPlaying = false
                                localMenuPlaying = false
                            }
                        ) return
                        Log.i(TAG, "tts_start AI — open inject source=$source")
                        return
                    }
                    // Wait: ONLY exact gemini_wait (once per call).
                    if (source == "gemini_wait") {
                        val duplicate = synchronized(sessionOwnershipLock) {
                            isSessionCurrent(generation, callInstanceId) && localWaitPlayedThisCall
                        }
                        if (duplicate) {
                            Log.i(TAG, "skip duplicate wait tts_start (already played this call)")
                            mutateCurrentSession(generation, callInstanceId) {
                                dropAgentPcm = true // keep dropping any accidental agent wait PCM
                            }
                            return
                        }
                        startLocalWait(source, generation, callInstanceId, inj)
                        return
                    }
                    // Other TTS (hold/goodbye/fail): stop local clips, clear queue.
                    if (!mutateCurrentSession(generation, callInstanceId) {
                            dropAgentPcm = false
                            localMenuPlaying = false
                            localWaitPlaying = false
                        }
                    ) return
                    // clearPending can wait behind a blocking AudioTrack.write. Keep it
                    // outside sessionOwnershipLock so call teardown remains non-blocking.
                    inj.clearPending()
                    Log.i(TAG, "tts_start source=$source cleared uplink queue")
                }
                "tts_end" -> {
                    val source = obj.optString("source")
                    if (source == "gemini_wait") {
                        if (!isSessionCurrent(generation, callInstanceId)) return
                        if (!mutateCurrentSession(generation, callInstanceId) {
                                dropAgentPcm = false
                                localWaitPlaying = false
                            }
                        ) return
                        Log.i(TAG, "tts_end gemini_wait — resume inject")
                    }
                }
                "reply_text", "tts_text" -> {
                    Log.i(TAG, "reply_text len=${obj.optString("text").length}")
                }
                "stop_local_menu" -> {
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    // No-op when LOCAL_MENU_ENABLED=false; still clear flags if stale.
                    Log.i(TAG, "stop_local_menu reason=${obj.optString("reason")} enabled=${BuildConfig.LOCAL_MENU_ENABLED}")
                    if (!mutateCurrentSession(generation, callInstanceId) {
                            localMenuPlaying = false
                        }
                    ) return
                    if (BuildConfig.LOCAL_MENU_ENABLED) inj.clearPending()
                }
                "dtmf" -> {
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    // The agent confirmed a DTMF key — stop local menu inject immediately.
                    Log.i(TAG, "agent dtmf digit=${obj.optString("digit")} — stop local menu")
                    if (!mutateCurrentSession(generation, callInstanceId) {
                            localMenuPlaying = false
                        }
                    ) return
                    inj.clearPending()
                }
                "owner_urgent_prompt" -> {
                    if (BuildConfig.STANDALONE && !ownerHandlingCallFlag) {
                        val urgentId = obj.optString("id").trim()
                        val caller = obj.optString("caller_id").ifBlank { currentCallerId() }
                        val callerName = obj.optString("caller_name")
                        val reason = obj.optString("reason")
                        if (!NotifyPolicy.isOn(this, NotifyEvent.URGENT)) {
                            // "Urgent call" off: no ring, no screen, no notice; the AI takes a message.
                            Log.i(TAG, "owner_urgent_prompt id=$urgentId — urgent notices are off, the AI keeps the call")
                            mainHandler.post { performDeclineUrgent(urgentId) }
                            return
                        }
                        pendingUrgentPromptId = urgentId
                        activeTakeoverCaller = caller
                        activeTakeoverCallerName = callerName
                        activeUrgentReason = reason
                        Log.i(TAG, "owner_urgent_prompt received id=$urgentId")
                        mainHandler.post {
                            notifyAndLaunchOwnerUi(
                                mode = "urgent_prompt",
                                callerId = caller,
                                callerName = callerName,
                                reason = reason,
                                urgentId = urgentId,
                                instanceId = callInstanceId.takeIf { it != NO_CALL_INSTANCE }
                                    ?: SilentInCallService.currentActiveCallInstanceId(),
                            )
                        }
                    }
                }
                "hangup" -> {
                    if (!isSessionCurrent(generation, callInstanceId)) return
                    // Whitelist urgent call or owner takeover: caller's call stays up.
                    if (SilentInCallService.isAddCallActiveOrMerged() || (BuildConfig.STANDALONE && ownerHandlingCallFlag)) {
                        Log.w(TAG, "agent hangup reason=${obj.optString("reason")} ignored: owner/add_call active")
                        return
                    }
                    Log.i(TAG, "agent hangup reason=${obj.optString("reason")}")
                    hangupFromAgent(generation, callInstanceId)
                }
            }
        } catch (_: Exception) {
        }
    }

    /**
     * Agent `add_call` (whitelist urgent call, media connection): dial the owner from
     * this call's SIM and merge the two calls ([SilentInCallService.startAddCall]).
     * Every step goes back as `add_call_result` on the media connection.
     */
    private fun handleAddCall(obj: org.json.JSONObject, callInstanceId: Long) {
        val id = obj.optString("id").trim()
        val number = obj.optString("number").trim()
        val answerTimeoutMs = obj.optLong("answer_timeout_ms", 25_000L).coerceIn(5_000L, 60_000L)
        Log.i(
            TAG,
            "add_call received id=$id number=${SilentInCallService.maskNumber(number)} " +
                "merge=${obj.optBoolean("merge", true)} answer_timeout_ms=$answerTimeoutMs instance=$callInstanceId",
        )
        val report: (String, String) -> Unit = { status, reason ->
            Log.i(TAG, "add_call_result id=$id status=$status reason=${reason.ifEmpty { "-" }}")
            val client = bridge
            if (client == null) {
                Log.w(TAG, "add_call_result id=$id status=$status not sent: media connection gone")
            } else {
                client.sendJson(
                    org.json.JSONObject()
                        .put("type", "add_call_result")
                        .put("id", id)
                        .put("status", status)
                        .put("reason", reason),
                )
            }
        }
        if (!Prefs.isAiCallEnabled(this)) {
            report("failed", "ai_call_disabled")
            return
        }
        if (id.isEmpty() || number.isEmpty()) {
            report("failed", "missing_id_or_number")
            return
        }
        DialRules.check(number, simCountryFor(Prefs.lastSimSubId(this)))?.let { why ->
            report("failed", why)
            return
        }
        mainHandler.post { SilentInCallService.startAddCall(this, id, number, answerTimeoutMs, report) }
    }

    /** End the cellular call when the agent sends `{"type":"hangup"}`. */
    private fun hangupFromAgent(generation: Long, callInstanceId: Long) {
        scope.launch {
            // Small settle so last TTS frame flushes into the injector.
            delay(250)
            if (!isSessionCurrent(generation, callInstanceId)) return@launch
            // Second guard: a whitelist urgent call is dialing the owner or merged.
            if (SilentInCallService.isAddCallActiveOrMerged()) {
                Log.w(TAG, "hangupFromAgent ignored: add_call dialing or merged — the caller's call stays up")
                return@launch
            }
            // The owner has the call (took it over, or it is an emergency call): only the
            // owner ends it, also when the connection to Bageo drops.
            if (BuildConfig.STANDALONE && (ownerHandlingCallFlag || SilentInCallService.isOwnersOnlyCallUp())) {
                Log.w(TAG, "hangupFromAgent ignored: the owner has the call")
                return@launch
            }
            var ok = SilentInCallService.disconnectActive(callInstanceId)
            if (!ok) {
                if (!isSessionCurrent(generation, callInstanceId)) return@launch
                try {
                    val telecom = getSystemService(TELECOM_SERVICE) as TelecomManager
                    @Suppress("DEPRECATION")
                    ok = telecom.endCall()
                    Log.i(TAG, "TelecomManager.endCall=$ok")
                } catch (e: SecurityException) {
                    Log.w(TAG, "endCall denied: ${e.message}")
                } catch (e: Exception) {
                    Log.w(TAG, "endCall failed: ${e.message}")
                }
            }
            if (!ok) {
                // Retry root ENDCALL a few times — some Pixel builds ignore a single event.
                for (i in 1..3) {
                    val res = RootShell.run("input keyevent 6", 5)
                    Log.i(TAG, "root KEYCODE_ENDCALL attempt=$i exit=${res.exit}")
                    delay(350)
                    if (!isSessionCurrent(generation, callInstanceId)) return@launch
                    if (!callActive) {
                        ok = true
                        break
                    }
                    if (!res.ok) {
                        Log.w(TAG, "root hangup fallback unavailable: exit=${res.exit}")
                        break
                    }
                }
            }
            if (!ok) {
                Log.e(TAG, "hangupFromAgent: all disconnect paths failed — caller may stay on the line")
            }
        }
    }

    /**
     * The media connection closed or failed during a call. There is no reconnect for a
     * call in progress, so unless it is open again after [MEDIA_LOST_HANGUP_MS] the call
     * is ended the way an agent `hangup` ends it, instead of leaving the caller in silence.
     */
    private fun onMediaConnectionLost(generation: Long, callInstanceId: Long, smoke: Boolean, reason: String) {
        if (smoke) return
        val watch = scope.launch(start = CoroutineStart.LAZY) {
            delay(MEDIA_LOST_HANGUP_MS)
            if (!isSessionCurrent(generation, callInstanceId)) return@launch
            val client = synchronized(sessionOwnershipLock) { bridge }
            if (client != null && client.isOpen()) {
                Log.i(TAG, "media connection open again — keep the call")
                return@launch
            }
            if (BuildConfig.STANDALONE && ownerHandlingCallFlag) {
                // The owner is talking on it: Bageo's connection is not needed for that.
                Log.i(TAG, "media connection still down, but the owner has the call — keep it")
                return@launch
            }
            Log.w(TAG, "media connection still down after ${MEDIA_LOST_HANGUP_MS}ms — hang up the call")
            hangupFromAgent(generation, callInstanceId)
        }
        val started = mutateCurrentSession(generation, callInstanceId) {
            if (mediaLostJob?.isActive != true) mediaLostJob = watch
        } && mediaLostJob === watch
        if (started) {
            Log.w(TAG, "media connection lost ($reason) — hang up in ${MEDIA_LOST_HANGUP_MS}ms unless it is back")
            watch.start()
        } else {
            watch.cancel()
        }
    }

    private fun notifyUplinkMissing() {
        if (uplinkMissingNotified) return
        uplinkMissingNotified = true
        postUplinkMissing()
    }

    private fun postUplinkMissing() {
        if (!NotifyPolicy.allOn(this)) return
        val nm = getSystemService(NotificationManager::class.java)
        val lc = Prefs.localized(this)
        val channelId = NotifyPolicy.legacyChannel(
            this,
            "call_stream_info",
            lc.getString(R.string.channel_info),
            NotificationManager.IMPORTANCE_LOW,
        )
        val n = NotificationCompat.Builder(this, channelId)
            .setContentTitle(lc.getString(R.string.uplink_missing_title))
            .setContentText(lc.getString(R.string.uplink_missing_text))
            .setSmallIcon(BageoStatusIcon.ALERT).setColor(BageoStatusIcon.accent(this)).addExtras(BageoStatusIcon.extras())
            .setAutoCancel(true)
            .setSilent(true)
            .build()
        nm.notify(NOTIF_INFO_ID, n)
    }

    private fun endCallSession() {
        var endingInstance = NO_CALL_INSTANCE
        var oldInjector: UplinkInjector? = null
        var oldBridge: BridgeClient? = null
        var oldAnswerJob: Job? = null
        var oldLocalMenuJob: Job? = null
        var oldLocalWaitJob: Job? = null
        var oldCaptureJob: Job? = null
        var oldSessionJob: Job? = null
        var oldMediaLostJob: Job? = null
        var oldOutboundExpiry: Runnable? = null
        var outboundCallId: String? = null
        var outboundTaskId: String? = null
        var capturedCaller = ""
        var wasIdle = false
        var rangUnanswered = false
        val invalidatedGeneration = synchronized(sessionOwnershipLock) {
            val invalidated = sessionGeneration.incrementAndGet()
            endingInstance = mediaCallInstance.getAndSet(NO_CALL_INSTANCE)
            capturedCaller = (if (endingInstance != NO_CALL_INSTANCE) {
                callDetailsFor(endingInstance).callerId
            } else {
                ""
            }).ifBlank { pendingOutboundNumber.orEmpty() }
                .ifBlank { currentCallerId() }
            wasIdle = !callActive && bridge == null && injector == null &&
                answerJob == null && localMenuJob == null && localWaitJob == null &&
                captureJob == null && sessionJob == null && pendingOutboundCallId == null
            rangUnanswered = answerScheduled && !callActive
            callActive = false
            callStartedAtMs = 0L
            liveAlerted = false
            liveAlertToRun = LiveAlert.NONE
            cancelLiveHeadsUp()
            VerdictBanner.clear()
            answerScheduled = false
            localMenuPlaying = false
            localWaitPlaying = false
            localWaitPlayedThisCall = false
            dropAgentPcm = false
            oldAnswerJob = answerJob.also { answerJob = null }
            oldLocalMenuJob = localMenuJob.also { localMenuJob = null }
            oldLocalWaitJob = localWaitJob.also { localWaitJob = null }
            oldCaptureJob = captureJob.also { captureJob = null }
            oldSessionJob = sessionJob.also { sessionJob = null }
            oldMediaLostJob = mediaLostJob.also { mediaLostJob = null }
            oldInjector = injector.also { injector = null }
            oldBridge = bridge.also { bridge = null }
            outboundCallId = pendingOutboundCallId.also { pendingOutboundCallId = null }
            pendingOutboundNumber = null
            outboundTaskId = pendingOutboundTaskId.also { pendingOutboundTaskId = null }
            pendingOutboundDialed = false
            agentCallbackPending = false
            oldOutboundExpiry = pendingOutboundExpiry.also { pendingOutboundExpiry = null }
            if (oldInjector != null) {
                // Do not call the injector's stop method on the service main thread. The
                // worker may be blocked in AudioTrack.write and native teardown can
                // exceed Android's service ANR window.
                injectorStopFuture = try {
                    injectorStopExecutor.submit {
                        try {
                            oldInjector?.stop()
                        } catch (e: Exception) {
                            Log.w(TAG, "injector stop: ${e.message}")
                        }
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "schedule injector stop failed", e)
                    null
                }
            }
            invalidated
        }
        oldMediaLostJob?.cancel()
        oldOutboundExpiry?.let { mainHandler.removeCallbacks(it) }
        if (outboundCallId != null) saveAgentDial()
        // IDLE clears the ring before it gets here: this is a session torn down while it still rang.
        if (rangUnanswered) sendIncomingCancel(CANCEL_ERROR)
        if (wasIdle) {
            Log.i(TAG, "endCallSession invalidated idle generation=$invalidatedGeneration")
            return
        }
        Log.i(TAG, "endCallSession instance=$endingInstance hasBridge=${oldBridge != null} hasInj=${oldInjector != null}")
        oldAnswerJob?.cancel()
        oldLocalMenuJob?.cancel()
        oldLocalWaitJob?.cancel()
        oldCaptureJob?.cancel()
        oldSessionJob?.cancel()
        // Injector stop is already scheduled above; keep WS teardown independent so a
        // stuck AudioTrack cannot delay call_end or block the service main thread.
        // The next session waits for this stop before creating a fresh AudioTrack.
        val serial = deviceSerial()
        val caller = capturedCaller
        val client = oldBridge
        // Close WS off critical path but without waiting for hangup race.
        scope.launch {
            try {
                // Contract B: how the call ended (Telecom's cause), when it is known.
                val cause = awaitDisconnectCause(endingInstance)
                // In-call session WS (inbound + outbound audio path).
                client?.sendCallEnd(serial, caller, cause)
                // CONTROL_IDLE path: agent callback state machine needs call_id/task_id.
                if (outboundCallId != null) {
                    val end = org.json.JSONObject()
                        .put("type", "call_end")
                        .put("call_id", outboundCallId)
                        .put("task_id", outboundTaskId.orEmpty())
                        .put("serial", serial)
                        .put("reason", "normal")
                    cause?.let { end.put("disconnect_cause", it) }
                    sendControlOrQueue(end)
                }
                delay(80)
            } catch (_: Exception) {
            } finally {
                try {
                    client?.close()
                } catch (_: Exception) {
                }
            }
        }
        Prefs.clearLastCallerId(this)
        updateNotification(getString(R.string.notification_text_armed))
    }

    /**
     * Telecom's disconnect cause of call [instanceId] for `call_end`. The session can end on
     * TelephonyManager's IDLE a moment before Telecom reports the cause, so wait briefly
     * for it; a session replaced while a call is still up does not wait. Null: not known.
     */
    private suspend fun awaitDisconnectCause(instanceId: Long): String? {
        val deadline = SystemClock.elapsedRealtime() + DISCONNECT_CAUSE_WAIT_MS
        while (true) {
            SilentInCallService.disconnectCauseFor(instanceId)?.let { return it }
            if (SilentInCallService.hasLiveCalls() || SystemClock.elapsedRealtime() >= deadline) return null
            delay(DISCONNECT_CAUSE_POLL_MS)
        }
    }

    /** Push a late EXTRA CID onto the existing media WS as `ringing` (agent waits on empty hello). */
    private fun forwardCallerIdIfMediaLive(callerId: String) {
        if (callerId.isBlank()) return
        val client = synchronized(sessionOwnershipLock) { bridge }
        if (client == null) return
        client.sendRinging(deviceSerial(), callerId)
        Log.i(TAG, "late caller_id forwarded to media WS len=${callerId.length}")
    }

    /**
     * Number of the call in progress: this call's own (SilentInCallService), else the
     * stored one. Blank = hidden or unknown; never an older call's number (the call log
     * only lists a call after it ended, so it always held the previous caller).
     */
    private fun currentCallerId(): String = callDetailsFor(currentCallInstanceForTelephony()).callerId

    private fun cancelPendingServiceStop(reason: String) {
        val oldToken = pendingServiceStopToken
        pendingServiceStopToken = NO_PENDING_SERVICE_STOP
        serviceStopWatchdog?.let { mainHandler.removeCallbacks(it) }
        serviceStopWatchdog = null
        if (oldToken != NO_PENDING_SERVICE_STOP) {
            Log.i(TAG, "pending service stop invalidated token=$oldToken reason=$reason")
        }
    }

    private fun finishServiceStop(
        stopToken: Long,
        startId: Int,
        guard: LocalAudioGuard?,
        restored: Boolean,
    ) {
        if (pendingServiceStopToken != stopToken) {
            Log.i(TAG, "ignore stale service stop callback token=$stopToken")
            return
        }
        pendingServiceStopToken = NO_PENDING_SERVICE_STOP
        serviceStopWatchdog?.let { mainHandler.removeCallbacks(it) }
        serviceStopWatchdog = null
        if (restored && audioGuard === guard) audioGuard = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        val stopped = stopSelfResult(startId)
        Log.i(TAG, "service stop complete token=$stopToken restored=$restored stopped=$stopped")
    }

    private fun disarmAndStop(startId: Int) {
        cancelPendingServiceStop("superseded by ACTION_STOP")
        val stopToken = stopRequestSequence.incrementAndGet()
        pendingServiceStopToken = stopToken
        endCallSession()
        callStateWatchdogJob?.cancel()
        callStateWatchdogJob = null
        stopControlClient()
        unregisterPhoneCallbacks()
        val guard = audioGuard
        if (guard == null) {
            finishServiceStop(stopToken, startId, null, restored = true)
            return
        }
        // Restore is serialized on LocalAudioGuard's worker. Stopping the service
        // first could let Android kill the process with the restore still queued.
        val watchdog = Runnable {
            if (pendingServiceStopToken == stopToken) {
                Log.e(
                    TAG,
                    "audio restore did not finish within ${SERVICE_STOP_RESTORE_TIMEOUT_MS}ms; " +
                        "stopping service without blocking main thread",
                )
                finishServiceStop(stopToken, startId, guard, restored = false)
            }
        }
        serviceStopWatchdog = watchdog
        mainHandler.postDelayed(watchdog, SERVICE_STOP_RESTORE_TIMEOUT_MS)
        guard.restore {
            finishServiceStop(stopToken, startId, guard, restored = true)
        }
    }

    override fun onDestroy() {
        anyCallBusy = false
        stopLocalRingtone()
        mainHandler.removeCallbacks(emergencyPauseOver)
        mainHandler.removeCallbacks(consoleLinkCheck)
        mainHandler.removeCallbacks(remindLinkEnd)
        remindLock?.let { if (it.isHeld) it.release() }
        mainHandler.removeCallbacks(calendarRefresh)
        if (instance === this) instance = null
        // A call ringing for (or answered by) the owner through OwnerRing keeps the AI off it,
        // and so does a call the owner has that is still up (the service may come back for it).
        if (!OwnerRing.isHandedToOwner() && !hasCallForOwner()) ownerHandlingCallFlag = false
        wakeController?.releaseNow()
        wakeController = null
        stopWatchingSimChanges()
        PhoneModeManager.removeListener(modeListener)
        LiveCallHub.removeListener(liveListener)
        mainHandler.removeCallbacks(liveNoticeUpdate)
        smsSender?.close()
        smsSender = null
        cancelPendingServiceStop("service destroyed")
        endCallSession()
        callStateWatchdogJob?.cancel()
        callStateWatchdogJob = null
        stopControlClient()
        unregisterPhoneCallbacks()
        audioGuard?.restore()
        audioGuard = null
        scope.cancel()
        // Allow an already queued injector stop to finish, but reject future work.
        injectorStopExecutor.shutdown()
        super.onDestroy()
    }

    private val liveNoticeUpdate = Runnable {
        liveNoticePosted = false
        liveNoticeAt = SystemClock.elapsedRealtime()
        updateNotification()
    }

    /**
     * Main thread, from [LiveCallHub]: a new line, verdict or note state. The AI's call notice
     * shows the newest line; it is rebuilt at most once a second (Android limits updates).
     */
    private fun onLiveStateChanged() {
        if (!callActive || ownerHandlingCallFlag || liveNoticePosted) return
        val wait = (liveNoticeAt + LIVE_NOTICE_GAP_MS - SystemClock.elapsedRealtime()).coerceAtLeast(0L)
        liveNoticePosted = true
        mainHandler.postDelayed(liveNoticeUpdate, wait)
    }

    private fun updateNotification(text: String? = null) {
        val nm = getSystemService(NotificationManager::class.java)
        if (shouldHideIdleNotification()) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            nm.cancel(NOTIF_ID)
            return
        }
        val body = text ?: Prefs.localized(this).getString(R.string.notification_text_armed)
        val alertedBefore = liveAlerted
        try {
            nm.notify(NOTIF_ID, buildNotification(body))
        } catch (e: IllegalArgumentException) {
            // Android refuses a call style notification outside a foreground service.
            Log.w(TAG, "call style notification refused, posting the plain one: ${e.message}")
            liveAlerted = alertedBefore
            nm.notify(NOTIF_ID, buildNotification(body, callStyle = false))
        }
        if (callActive && !ownerHandlingCallFlag) {
            LiveUpdateEnhancers.onLiveNoticePosted(this)
        }
        runLiveAlert()
    }

    /**
     * What the system does not do for the AI's call notice during a call: it drops the notice's
     * vibration (it plays only its own short in-call beep), and its full-screen intent has not been
     * seen to launch. Done here once, right after the first post: the vibration as the settings
     * say, and, with style `full`, the live call screen itself (screen in use or not).
     * The sound the system holds back is the notice sound only (see [LiveAlert.appSound]).
     */
    private fun runLiveAlert() {
        val a = liveAlertToRun
        liveAlertToRun = LiveAlert.NONE
        when (a.headsUp) {
            HeadsUp.BANNER -> postLiveHeadsUp()
            HeadsUp.CARD -> postLiveCard()
            HeadsUp.NONE -> {}
        }
        if (a.vibrateInCall) NotifyPolicy.vibrateLiveNotice(this)
        // A notification sound only (USAGE_NOTIFICATION): the call's muted microphone and the
        // earpiece volume LocalAudioGuard holds are left alone.
        if (a.appSound || a.appVibrate) NotifyPolicy.alertLocal(this, a.appSound, a.appVibrate)
        if (a.launchScreen) {
            try {
                startActivity(LiveIntents.previewIntent(this))
            } catch (e: Exception) {
                Log.w(TAG, "live call screen not opened: ${e.javaClass.simpleName}")
                // Not opened on a screen in use: the banner shows the call instead.
                if (a.headsUp == HeadsUp.NONE && OwnerRing.screenInUse(this)) postLiveHeadsUp()
            }
        }
    }

    /**
     * The ongoing call notice only draws a chip on a screen in use, so the heads-up banner for
     * style banner/full is a second notice: not ongoing, gone after a few seconds, in the same
     * channel (so it carries the sound and vibration as set) and never alerting again.
     */
    private fun postLiveHeadsUp() {
        try {
            val nm = getSystemService(NotificationManager::class.java) ?: return
            val pi = LiveIntents.quickCardPi(this, 303)
            val b = NotificationCompat.Builder(this, ensureLiveCallChannel())
                .setContentTitle(liveHeadsUpTitle)
                .setContentText(liveHeadsUpText)
                .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(this)).addExtras(BageoStatusIcon.extras())
                .setContentIntent(pi)
                .setAutoCancel(true)
                .setOngoing(false)
                .setOnlyAlertOnce(true)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_CALL)
                .setTimeoutAfter(LIVE_HEADS_UP_MS)
            NotifyPolicy.decorate(this, b, NotifyEvent.AI_LIVE)
            nm.notify(NOTIF_LIVE_HEADS_UP_ID, b.build())
        } catch (e: Exception) {
            Log.w(TAG, "live heads-up notice not posted: ${e.javaClass.simpleName}")
        }
    }

    /** Style float: Bageo's floating card (as for the other events). Not drawn: nothing else is owed, the chip and sound stay. */
    private fun postLiveCard() {
        val pi = LiveIntents.quickCardPi(this, 303)
        val card = FloatEventCard(NotifyEvent.AI_LIVE, liveHeadsUpTitle, liveHeadsUpText, emptyList(), pi)
        if (!FloatEvents.post(this, card)) Log.i(TAG, "live float card not drawn (permission, locked or app on screen)")
    }

    /** The call whose in-call scam alert went out (one per call). */
    @Volatile private var scamAlertedCallId: String? = null

    /**
     * A scam verdict during the AI's call: one notice right away, under the "suspected scam"
     * settings. It shares its tag with the call's scam summary, which later replaces it quietly.
     */
    private fun alertScamInCall(id: String, obj: org.json.JSONObject) {
        val alert = NotifyRules.scamAlertInCall(
            kind = obj.optString("kind"),
            released = obj.optBoolean("released", false),
            callActive = callActive,
            ownerHandling = ownerHandlingCallFlag,
            callId = id,
            alertedCallId = scamAlertedCallId,
            scamOn = NotifyPolicy.isDeliverable(this, NotifyEvent.SCAM),
        )
        if (!alert) return
        scamAlertedCallId = id
        val name = NotifyPolicy.eventName(this, NotifySettingsStore.kv(this), NotifyEvent.SCAM)
        val headline = LiveCallHub.state()?.verdict?.headline.orEmpty()
        try {
            LocalNotices.show(
                this,
                org.json.JSONObject()
                    .put("kind", "scam")
                    .put("call_id", id)
                    .put("caller_id", activeTakeoverCaller.ifBlank { currentCallerId() })
                    .put("title", name)
                    .put("body", headline.ifBlank { name })
                    .put("scam", true),
            )
            Log.i(TAG, "in-call scam alert posted")
        } catch (e: Exception) {
            Log.w(TAG, "in-call scam alert failed: ${e.javaClass.simpleName}")
        }
    }

    private fun cancelLiveHeadsUp() {
        try {
            getSystemService(NotificationManager::class.java)?.cancel(NOTIF_LIVE_HEADS_UP_ID)
        } catch (_: Exception) {
        }
    }

    /** The agent's reply to `incoming`: ring [delayMs], or decline/direct-pickup. */
    private data class AnswerPlan(
        val delayMs: Long,
        val reject: Boolean,
        val ownerPickup: Boolean = false,
        val callerName: String = "",
        val reason: String = "",
    )

    /** The plan to start with, and (Standalone, no reply in time) the reply still awaited. */
    private class AnswerPlanStart(val plan: AnswerPlan, val late: CompletableDeferred<AnswerPlan>?)

    /** What the agent is told about a call: number ("" = hidden), SIM country and subscription. */
    private data class AgentCallDetails(
        val callerId: String,
        val simCountry: String,
        val simSubId: Int?,
        /** The call's instance in [SilentInCallService] (0 = not known). */
        val instanceId: Long = NO_CALL_INSTANCE,
    )

    /** How an OFFHOOK call is handled: with the AI, as the owner's own call, or not yet known. */
    internal enum class OffhookKind { AI, OWN, UNKNOWN }

    private var postedGap: AnswerReadiness.Gap? = null

    private fun buildNotification(text: String, callStyle: Boolean = true): Notification {
        val lc = Prefs.localized(this)
        val channelId = NotifyPolicy.legacyChannel(
            this,
            "call_stream_silent",
            lc.getString(R.string.channel_service),
            NotificationManager.IMPORTANCE_MIN,
        )
        val pi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val enabled = Prefs.isAiCallEnabled(this)
        if (!BuildConfig.STANDALONE) {
            return NotificationCompat.Builder(this, channelId)
                .setContentTitle(lc.getString(R.string.notification_title))
                .setContentText(if (enabled) text else lc.getString(R.string.notification_text_normal))
                .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(this)).addExtras(BageoStatusIcon.extras())
                .setContentIntent(pi)
                .setOngoing(true)
                .setSilent(true)
                .setPriority(NotificationCompat.PRIORITY_MIN)
                .build()
        }
        val inAiCall = callActive && !ownerHandlingCallFlag
        if (NotifyRules.hideAiLiveNotice(inAiCall, NotifyPolicy.isDeliverable(this, NotifyEvent.AI_LIVE))) {
            // "AI on call" off: the service's own silent notice, no caller, no call style, no alert.
            postedGap = AnswerReadiness.Gap.NONE
            return NotificationCompat.Builder(this, channelId)
                .setContentTitle(standaloneString("sa_call_idle_title", "AI answering is on"))
                .setContentText(standaloneString("sa_call_idle_text", "AI answers your calls first"))
                .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(this)).addExtras(BageoStatusIcon.extras())
                .setContentIntent(pi)
                .setOngoing(true)
                .setSilent(true)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                .setPriority(NotificationCompat.PRIORITY_MIN)
                .build()
        }
        // A call the owner dialed by hand (AI mode): shown like a call the owner took over.
        val ownCallUp = !inAiCall && !ownerHandlingCallFlag && enabled && SilentInCallService.isOwnCallInProgress()
        val ownerOnCall = ownerHandlingCallFlag || ownCallUp
        // A call in progress gets its own channel: shown with the alerting notifications
        // (expanded, buttons visible) instead of the collapsed silent section.
        val live = inAiCall || ownerOnCall
        val gap = if (enabled && !live) {
            AnswerReadiness.refreshKey { mainHandler.post { updateNotification() } }
            AnswerReadiness.firstGap(this)
        } else {
            AnswerReadiness.Gap.NONE
        }
        postedGap = gap
        val title = when {
            inAiCall -> standaloneString("sa_notif_ai_call_title", "AI on call")
            ownerOnCall -> standaloneString("sa_notif_owner_call_title", "On call (Owner)")
            enabled && gap != AnswerReadiness.Gap.NONE ->
                standaloneString("sa_call_notready_title", "AI answering isn't ready")
            enabled -> standaloneString("sa_call_idle_title", "AI answering is on")
            else -> lc.getString(R.string.notification_text_normal)
        }
        val rawCallerNumber = activeTakeoverCaller.ifBlank { currentCallerId() }
        val simIso = Prefs.lastSimCountry(this).ifBlank { null }
        val formattedCallerNumber = if (rawCallerNumber.isNotBlank()) {
            LiveText.formatNumber(rawCallerNumber, simIso, simIso)
        } else {
            ""
        }
        val callerKnown = activeTakeoverCallerName.ifBlank { formattedCallerNumber }
        val callerLabel = callerKnown.ifBlank { text }
        val contentText = when {
            live -> callerLabel
            enabled && gap != AnswerReadiness.Gap.NONE -> when (gap) {
                AnswerReadiness.Gap.MODULE -> standaloneString("sa_call_notready_module", "The module isn't running")
                AnswerReadiness.Gap.PERMISSIONS -> standaloneString("sa_call_notready_perms", "Call permissions are missing")
                AnswerReadiness.Gap.DIALER -> standaloneString("sa_call_notready_dialer", "Bageo isn't the default phone app")
                AnswerReadiness.Gap.SCREENING -> standaloneString("sa_call_notready_screening", "Bageo isn't the call screening app")
                else -> standaloneString("sa_call_notready_key", "No AI key yet")
            }
            enabled -> standaloneString("sa_call_idle_text", "AI answers your calls first")
            else -> lc.getString(R.string.notification_text_normal)
        }
        val persistentIdle = Prefs.isStandalonePersistentNotif(this) && NotifyPolicy.allOn(this)
        // The call this notice is about: its buttons act on that call only.
        val noticeInstance = if (live) currentCallInstanceForTelephony() else NO_CALL_INSTANCE
        // The AI's call as the live preview sees it: newest line, verdict, "tell the AI".
        val liveState = if (inAiCall && NotifyPolicy.isOn(this, NotifyEvent.AI_LIVE)) {
            LiveCallHub.state()?.takeIf { it.phase == LivePhase.AI_ANSWERING && !LiveCallHub.isReplay() }
        } else {
            null
        }
        val uiRtl = LiveText.isUiRtl(this)
        val liveRecentLines = liveState?.let { s ->
            s.lines.filter { (it.who == com.pixelcallai.streamer.live.Who.CALLER || it.who == com.pixelcallai.streamer.live.Who.AI) && it.text.isNotBlank() }
                .takeLast(3)
                .map { line ->
                    val speaker = LiveCallHub.label(this, if (line.who == com.pixelcallai.streamer.live.Who.AI) "who_ai" else "who_caller")
                    val words = android.text.BidiFormatter.getInstance(uiRtl).unicodeWrap(LiveText.shownText(s, line))
                    "$speaker · $words"
                }
        }.orEmpty()
        val aiWho = liveState?.let { LiveText.callerTitle(this, it) }?.ifBlank { null } ?: callerKnown.ifBlank { title }
        val aiStatus = if (liveState != null) {
            LiveCallHub.label(this, if (liveState.aiSpeaking) "ai_speaking" else "ai_listening")
        } else {
            title
        }
        val aiVerdict = liveState?.let { LiveText.verdictLine(it.verdict) }.orEmpty()
        val aiFields = LiveNoticeText.build(aiWho, aiStatus, aiVerdict, liveRecentLines)
        val contentPi = if (liveState != null) {
            LiveIntents.quickCardPi(this, 302)
        } else if (ownerOnCall) {
            PendingIntent.getActivity(
                this,
                300,
                ownerCallIntent("in_call", rawCallerNumber, activeTakeoverCallerName, "", "", noticeInstance),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        } else {
            pi
        }
        // The AI's call notice alerts once per call, as the "AI on call" settings say; the channel
        // carries the sound and vibration. Not while a call screen or the app is on show.
        val liveAlert = if (inAiCall) {
            val first = !liveAlerted
            liveAlerted = true
            val screenShowing = LiveCallHub.isSurfaceShown(SurfaceKind.PREVIEW) || consoleVisible ||
                OwnerRing.isCallScreenShowing(noticeInstance)
            NotifyPolicy.liveAlert(this, first, screenShowing, ownerOnCall)
        } else {
            LiveAlert.NONE
        }
        if (liveAlert.alert) {
            liveAlertToRun = liveAlert
            liveHeadsUpTitle = title
            liveHeadsUpText = if (inAiCall) aiFields.title else callerLabel
        }
        // With a heads-up notice the ongoing one stays quiet: the extra notice carries the sound.
        val ongoingAlert = liveAlert.alert && !liveAlert.quietOngoing
        // Standby: "keep the notice" shows Bageo's icon in the status bar (a low, silent channel of
        // its own, with the switch to a normal phone); otherwise it is folded away at the bottom.
        val idle = NotifyRules.idleNotice(persistentIdle, enabled)
        val idleChannelId = if (idle.lowChannel) {
            NotifyPolicy.legacyChannel(
                this,
                idle.channelId,
                lc.getString(R.string.channel_service),
                NotificationManager.IMPORTANCE_LOW,
                silent = true,
            )
        } else {
            channelId
        }
        val builder = NotificationCompat.Builder(this, if (live) ensureLiveCallChannel() else idleChannelId)
            .setContentTitle(if (inAiCall) aiFields.title else title)
            .setContentText(if (inAiCall) aiFields.contentText else contentText)
            .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(this)).addExtras(BageoStatusIcon.extras())
            .setContentIntent(contentPi)
            .setOngoing(true)
            .setSilent(!ongoingAlert)
            .setPriority(
                when {
                    live -> NotificationCompat.PRIORITY_HIGH
                    idle.minPriority -> NotificationCompat.PRIORITY_MIN
                    else -> NotificationCompat.PRIORITY_LOW
                },
            )

        if (live) {
            builder.setCategory(NotificationCompat.CATEGORY_CALL)
                .setOnlyAlertOnce(!ongoingAlert)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                // A group of its own: never bundled (and folded away) with the call summaries.
                .setGroup(LIVE_CALL_GROUP)
            val started = liveState?.startedAtMs?.takeIf { it > 0 } ?: callStartedAtMs
            if (started > 0) {
                builder.setWhen(started)
                builder.setShowWhen(true)
                builder.setUsesChronometer(true)
            }
        }

        if (!live && idle.deferred) {
            builder.setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_DEFERRED)
        }

        val hangupPi = serviceActionPi(ACTION_OWNER_HANGUP, 102, instanceId = noticeInstance)
        val route = LiveCallRoute.decide(
            LiveCallRoute.Inputs(
                sdk = Build.VERSION.SDK_INT,
                promoted = LiveUpdateEnhancers.lastPromoted,
                style = NotifyPolicy.settings(this).events[NotifyEvent.AI_LIVE]?.style.orEmpty(),
                canDrawOverlay = false,
            ),
        )
        val useCallStyle = live && callStyle && route.ongoingStyle == LiveCallRoute.OngoingStyle.CALL_STYLE
        if (useCallStyle) {
            // Android 12+: standard CallStyle ongoing notification with system Hang up button.
            val personName = if (inAiCall) aiFields.title else callerKnown.ifBlank { title }
            val person = androidx.core.app.Person.Builder()
                .setName(personName)
                .setImportant(true)
                .build()
            builder.setStyle(NotificationCompat.CallStyle.forOngoingCall(person, hangupPi))
            if (inAiCall) {
                builder.setContentText(aiFields.contentText)
                aiFields.subText?.let { builder.setSubText(it) }
                builder.addAction(
                    android.R.drawable.ic_menu_call,
                    standaloneString("sa_btn_takeover", "Take over"),
                    takeoverScreenPi(101, "", rawCallerNumber, noticeInstance),
                )
                liveState?.let { addLiveActions(builder, it) }
            } else {
                builder.setContentText(title)
            }
        } else if (inAiCall) {
            // Below Android 12 (or CallStyle fallback): standard ongoing notification + BigTextStyle.
            builder.setContentTitle(aiFields.title)
            builder.setContentText(aiFields.contentText)
            aiFields.subText?.let { builder.setSubText(it) }
            builder.setStyle(NotificationCompat.BigTextStyle().bigText(aiFields.bigText))
            builder.addAction(
                android.R.drawable.ic_menu_call,
                standaloneString("sa_btn_takeover", "Take over"),
                takeoverScreenPi(101, "", rawCallerNumber, noticeInstance),
            )
            builder.addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                standaloneString("sa_btn_hangup", "Hang up"),
                hangupPi,
            )
            liveState?.let { addLiveActions(builder, it) }
        } else if (ownerOnCall) {
            builder.addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                standaloneString("sa_btn_hangup", "Hang up"),
                hangupPi,
            )
        } else if (idle.switchButton) {
            builder.addAction(
                android.R.drawable.ic_menu_revert,
                standaloneString("sa_btn_switch_normal", "Normal phone"),
                serviceActionPi(ACTION_SWITCH_TO_NORMAL, 103),
            )
        }
        if (liveAlert.fullScreen) builder.setFullScreenIntent(LiveIntents.previewPi(this, 302), true)
        if (live) NotifyPolicy.decorate(this, builder, NotifyEvent.AI_LIVE)
        if (liveState != null) {
            try {
                LiveCallHub.onEnhanced(NotificationEnhancers.enhance(this, builder, liveState))
            } catch (e: Exception) {
                Log.w(TAG, "live notice enhance failed: ${e.javaClass.simpleName}")
            }
        }
        val built = builder.build()
        return if (liveState != null) {
            LiveUpdateEnhancers.promoteNotification(this, built, liveState)
        } else {
            built
        }
    }

    /**
     * The live preview's parts of the AI's call notice: "Tell the AI" (RemoteInput reply box,
     * also usable from the lock screen once unlocked). Tapping the notice itself opens Layer 2
     * ([CallQuickCardActivity]) -> Layer 3 ([CallPreviewActivity]).
     */
    private fun addLiveActions(builder: NotificationCompat.Builder, s: LiveState) {
        val reply = androidx.core.app.RemoteInput.Builder(LiveIntents.KEY_NOTE)
            .setLabel(LiveCallHub.label(this, "note_hint_reply"))
            .build()
        val tell = NotificationCompat.Action.Builder(
            android.R.drawable.ic_menu_edit,
            LiveCallHub.label(this, "btn_tell_ai"),
            LiveIntents.receiverPi(this, LiveIntents.DO_NOTE, 104, mutable = true),
        )
            .addRemoteInput(reply)
            .setAllowGeneratedReplies(false)
            .setShowsUserInterface(false)
            .build()
        builder.addAction(tell)
    }

    /** Channel of the notification while a call is in progress: high importance, silent. */
    private fun ensureLiveCallChannel(): String = NotifyPolicy.channel(this, NotifyEvent.AI_LIVE)

    private fun standaloneString(name: String, fallback: String): String = try {
        val id = resources.getIdentifier(name, "string", packageName)
        if (id != 0) Prefs.localized(this).getString(id) else fallback
    } catch (_: Exception) {
        fallback
    }

    private fun serviceActionPi(
        action: String,
        code: Int,
        urgentId: String? = null,
        instanceId: Long = NO_CALL_INSTANCE,
    ): PendingIntent {
        val i = Intent(this, CallAudioService::class.java).setAction(action)
        if (!urgentId.isNullOrBlank()) i.putExtra(EXTRA_URGENT_ID, urgentId)
        // The button acts on this call only ([CallScreenRules.buttonTargets]).
        if (instanceId != NO_CALL_INSTANCE) i.putExtra(EXTRA_BUTTON_CALL, instanceId)
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            PendingIntent.getForegroundService(this, code, i, flags)
        } else {
            PendingIntent.getService(this, code, i, flags)
        }
    }

    /** Some call is still there (the service ends, the owner's call may go on). */
    private fun hasCallForOwner(): Boolean =
        SilentInCallService.hasLiveCalls() || effectiveCallState().let { it != null && it != TelephonyManager.CALL_STATE_IDLE }

    /** The call a button names ([EXTRA_BUTTON_CALL]); 0 when it names none. */
    private fun buttonInstance(intent: Intent?): Long =
        intent?.getLongExtra(EXTRA_BUTTON_CALL, NO_CALL_INSTANCE) ?: NO_CALL_INSTANCE

    /**
     * The ringing call a button of call [buttonInstance] may act on: that very call while
     * it still rings, else none (0). A screen or notice left from a call that ended never
     * acts on the next call ([CallScreenRules.buttonTargets]).
     */
    private fun ringingTargetFor(buttonInstance: Long): Long {
        val ringing = SilentInCallService.ringingCallInstanceId()
        return if (CallScreenRules.buttonTargets(buttonInstance, ringing)) ringing else NO_CALL_INSTANCE
    }

    /**
     * The AI's call a "take over" of call [buttonInstance] may act on: that very call while
     * the AI is on it, else none (0).
     */
    private fun aiCallTargetFor(buttonInstance: Long): Long {
        val media = aiCallNow()
        if (!CallScreenRules.buttonTargets(buttonInstance, media)) return NO_CALL_INSTANCE
        return if (SilentInCallService.isLiveCallInstance(media) == false) NO_CALL_INSTANCE else media
    }

    /** The call the AI is on now (0 = none, or not known). */
    private fun aiCallNow(): Long {
        if (!callActive || ownerHandlingCallFlag) return NO_CALL_INSTANCE
        return mediaCallInstance.get().takeIf { it != NO_CALL_INSTANCE }
            ?: SilentInCallService.currentActiveCallInstanceId()
    }

    /**
     * "Take over" on a notification: opens the call screen, which then takes call
     * [instanceId] over ([OwnerRing.callScreenAction]); never a service that opens the
     * screen afterwards.
     */
    private fun takeoverScreenPi(
        code: Int,
        urgentId: String,
        callerId: String,
        instanceId: Long,
        callerName: String = activeTakeoverCallerName,
    ): PendingIntent =
        OwnerRing.callScreenAction(this, code, OwnerRing.DO_TAKEOVER, callerId, callerName, urgentId, instanceId = instanceId)

    /**
     * The owner takes the AI's call [buttonInstance] over, only while the AI is still on
     * that very call; a button that names no call (0) takes nothing. [fromScreen]: the call
     * screen asked, so it is not opened again.
     */
    private fun performOwnerTakeover(urgentId: String?, buttonInstance: Long = NO_CALL_INSTANCE, fromScreen: Boolean = false) {
        val aiOnCall = callActive && !ownerHandlingCallFlag
        val target = aiCallTargetFor(buttonInstance)
        if (!aiOnCall || target == NO_CALL_INSTANCE) {
            Log.i(TAG, "take over: call instance=$buttonInstance is not the AI's call now — nothing taken")
            return
        }
        stopLocalRingtone()
        cancelOwnerCallNotification()
        ownerHandlingCallFlag = true
        val effectiveUrgent = urgentId?.takeIf { it.isNotBlank() } ?: pendingUrgentPromptId.orEmpty()
        pendingUrgentPromptId = null
        val client = synchronized(sessionOwnershipLock) {
            localMenuPlaying = false
            localWaitPlaying = false
            dropAgentPcm = true
            localMenuJob?.cancel()
            localWaitJob?.cancel()
            captureJob?.cancel()
            bridge
        }
        injector?.let { inj ->
            injector = null
            injectorStopFuture = try {
                injectorStopExecutor.submit { try { inj.stop() } catch (_: Exception) {} }
            } catch (_: Exception) { null }
        }
        if (effectiveUrgent.isNotBlank()) {
            client?.sendJson(
                org.json.JSONObject()
                    .put("type", "add_call_result")
                    .put("id", effectiveUrgent)
                    .put("status", "merged"),
            )
        }
        client?.sendJson(
            org.json.JSONObject()
                .put("type", "owner_takeover")
                .put("serial", deviceSerial())
                .apply { if (effectiveUrgent.isNotBlank()) put("urgent_id", effectiveUrgent) },
        )
        audioGuard?.stopHoldLoop()
        audioGuard?.restoreForOwnCall()
        SilentInCallService.unmuteOwnCall()
        updateNotification()
        if (!fromScreen) {
            launchOwnerCallUi(
                mode = "in_call",
                callerId = activeTakeoverCaller.ifBlank { currentCallerId() },
                callerName = activeTakeoverCallerName,
                reason = "",
                urgentId = "",
                instanceId = target,
            )
        }
        Log.i(TAG, "owner took over live call instance=$target urgentId=$effectiveUrgent")
    }

    private fun performDeclineUrgent(urgentId: String) {
        stopLocalRingtone()
        cancelOwnerCallNotification()
        val id = urgentId.ifBlank { pendingUrgentPromptId.orEmpty() }
        pendingUrgentPromptId = null
        if (id.isNotBlank()) {
            synchronized(sessionOwnershipLock) { bridge }?.sendJson(
                org.json.JSONObject()
                    .put("type", "add_call_result")
                    .put("id", id)
                    .put("status", "failed")
                    .put("reason", "owner_declined"),
            )
        }
        Log.i(TAG, "owner declined urgent prompt id=$id — AI resumes")
    }

    /**
     * The owner answers the whitelist call [buttonInstance] (0 = the call that rings): only
     * while that very call still rings. [fromScreen]: the call screen asked; it shows the
     * call controls itself once the call is up, so it is not opened again.
     */
    private fun performWhitelistAnswer(
        buttonInstance: Long = NO_CALL_INSTANCE,
        fromScreen: Boolean = false,
        openUiOnlyIfAnswered: Boolean = false,
    ): Boolean {
        val target = ringingTargetFor(buttonInstance.takeIf { it != NO_CALL_INSTANCE } ?: whitelistInstance)
        if (target == NO_CALL_INSTANCE) {
            Log.i(TAG, "whitelist answer: call instance=$buttonInstance no longer rings — nothing answered")
            return false
        }
        answerJob?.cancel()
        answerJob = null
        answerRetryJob?.cancel()
        answerRetryJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        answerScheduled = false
        stopLocalRingtone()
        cancelOwnerCallNotification()
        ownerHandlingCallFlag = true
        offhookWithoutAi = true
        audioGuard?.stopHoldLoop()
        audioGuard?.restoreForOwnCall()
        val ok = SilentInCallService.answerForOwner(target)
        Log.i(TAG, "whitelist answer instance=$target ok=$ok")
        updateNotification()
        if (!fromScreen && (ok || !openUiOnlyIfAnswered)) {
            launchOwnerCallUi(
                mode = "in_call",
                callerId = activeTakeoverCaller.ifBlank { currentCallerId() },
                callerName = activeTakeoverCallerName,
                reason = "",
                urgentId = "",
                instanceId = target,
            )
        }
        return ok
    }

    /** The owner gives the whitelist call [buttonInstance] to the AI: only while that very call still rings. */
    private fun performWhitelistHandToAi(buttonInstance: Long = NO_CALL_INSTANCE) {
        val target = ringingTargetFor(buttonInstance.takeIf { it != NO_CALL_INSTANCE } ?: whitelistInstance)
        if (target == NO_CALL_INSTANCE) {
            Log.i(TAG, "hand to AI: call instance=$buttonInstance no longer rings — nothing answered")
            return
        }
        answerJob?.cancel()
        answerJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        stopLocalRingtone()
        cancelOwnerCallNotification()
        ownerHandlingCallFlag = false
        offhookWithoutAi = false
        ringGivenUp = false
        answerRejected = false
        answerScheduled = true
        answerIssuedFor = null
        audioGuard?.silenceRingingCall()
        audioGuard?.startHoldLoop()
        startControlClient()
        answerSilently(target)
        Log.i(TAG, "whitelist incoming handed to AI by owner instance=$target")
    }

    /** The owner declines the whitelist call [buttonInstance]: only while that very call still rings. */
    private fun performWhitelistReject(buttonInstance: Long = NO_CALL_INSTANCE) {
        val target = ringingTargetFor(buttonInstance.takeIf { it != NO_CALL_INSTANCE } ?: whitelistInstance)
        if (target == NO_CALL_INSTANCE) {
            Log.i(TAG, "whitelist decline: call instance=$buttonInstance no longer rings — nothing declined")
            return
        }
        answerJob?.cancel()
        answerJob = null
        answerRetryJob?.cancel()
        answerRetryJob = null
        pendingAnswerPlan?.cancel()
        pendingAnswerPlan = null
        answerScheduled = false
        stopLocalRingtone()
        cancelOwnerCallNotification()
        // The call stays the owner's until it is gone (IDLE clears this): while it still
        // rings for a moment, nothing may take it for the AI or ring it again.
        ringGivenUp = true
        answerRejected = true
        ownerHandlingCallFlag = true
        offhookWithoutAi = true
        val ok = SilentInCallService.rejectRinging(byOwner = true, instanceId = target)
        Log.i(TAG, "whitelist call declined by the owner instance=$target ok=$ok")
    }

    /** Hang up call [buttonInstance] (0 = the call that is up), from the call screen or notice. */
    private fun performOwnerHangup(buttonInstance: Long = NO_CALL_INSTANCE) {
        if (buttonInstance != NO_CALL_INSTANCE) {
            // A screen or notice of a call that ended never ends the next call.
            val ok = SilentInCallService.disconnectInstance(buttonInstance)
            Log.i(TAG, "owner hang up instance=$buttonInstance ok=$ok")
            if (ok) {
                stopLocalRingtone()
                cancelOwnerCallNotification()
            }
            return
        }
        stopLocalRingtone()
        cancelOwnerCallNotification()
        if (!SilentInCallService.disconnectActive()) {
            try {
                @Suppress("DEPRECATION")
                (getSystemService(TELECOM_SERVICE) as TelecomManager).endCall()
            } catch (_: Exception) {
            }
        }
    }

    /**
     * Whitelist call ringing the owner directly, and the urgent prompt: [OwnerRing]'s ring
     * and vibration as an important alert ([RingHandoffRules.Kind.IMPORTANT]: past the
     * silent AI mode's own silence only). [playSound] / [vibrate] come from the event's settings.
     */
    private fun startLocalRingtone(callerId: String, playSound: Boolean, vibrate: Boolean) {
        OwnerRing.startImportantAlert(this, callerId, playSound = playSound, vibrate = vibrate)
    }

    private fun stopLocalRingtone() {
        OwnerRing.stopImportantAlert(this)
    }

    private fun ownerCallIntent(
        mode: String,
        callerId: String,
        callerName: String,
        reason: String,
        urgentId: String,
        instanceId: Long = NO_CALL_INSTANCE,
    ): Intent = Intent().apply {
        setClassName(this@CallAudioService, "com.pixelcallai.streamer.OwnerCallActivity")
        putExtra("mode", mode)
        putExtra("caller_id", callerId)
        putExtra("caller_name", callerName)
        putExtra("reason", reason)
        putExtra("urgent_id", urgentId)
        putExtra(OwnerRing.EXTRA_CALL, instanceId)
        addFlags(
            Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_SINGLE_TOP or
                Intent.FLAG_ACTIVITY_CLEAR_TOP,
        )
    }

    /**
     * Open the call screen for call [instanceId]. Not again while the screen already shows
     * that call: it follows the call by itself ([OwnerRing.isCallScreenShowing]).
     */
    private fun launchOwnerCallUi(
        mode: String,
        callerId: String,
        callerName: String,
        reason: String,
        urgentId: String,
        instanceId: Long = NO_CALL_INSTANCE,
    ) {
        if (OwnerRing.isCallScreenShowing(instanceId)) {
            Log.i(TAG, "call screen already shows call instance=$instanceId — not opened again")
            return
        }
        try {
            startActivity(ownerCallIntent(mode, callerId, callerName, reason, urgentId, instanceId))
        } catch (e: Exception) {
            Log.w(TAG, "launchOwnerCallUi failed: ${e.message}")
        }
    }

    /** What [notifyAndLaunchOwnerUi] showed, so the notice can be posted again quiet or with its banner. */
    private data class OwnerNotice(
        val mode: String,
        val callerId: String,
        val callerName: String,
        val reason: String,
        val urgentId: String,
        val instanceId: Long,
        /** Always quiet (the event is off, or Bageo's floating card carries the alert). */
        val forcedQuiet: Boolean = false,
        /** The notice may carry a full-screen intent (style full). */
        val allowFullScreen: Boolean = true,
    )

    /** The owner-call notice up now; null when none is. */
    @Volatile private var ownerNotice: OwnerNotice? = null
    /** [ownerNotice] was posted quiet: the call screen shows its call. */
    @Volatile private var ownerNoticeQuiet = false

    /**
     * The owner's ring for a whitelist call ([NotifyEvent.IMPORTANT_CALL]) or the urgent prompt
     * ([NotifyEvent.URGENT]), as its settings say ([NotifyRules.ownerAlert]): ring and vibration,
     * then full (call screen and full-screen notice), float (Bageo's card, a quiet notice; the
     * banner when the card is not drawn), banner, or tray. A switched-off urgent prompt goes back
     * to the AI; a switched-off important call keeps one quiet notice so it can still be answered.
     */
    private fun notifyAndLaunchOwnerUi(
        mode: String,
        callerId: String,
        callerName: String,
        reason: String,
        urgentId: String,
        instanceId: Long = NO_CALL_INSTANCE,
    ) {
        val urgent = mode == "urgent_prompt"
        val plan = NotifyPolicy.ownerAlert(this, urgent)
        if (plan.declineUrgent) {
            performDeclineUrgent(urgentId)
            return
        }
        startLocalRingtone(callerId, playSound = plan.ring, vibrate = plan.vibrate)
        if (!plan.notice) return
        val n = OwnerNotice(
            mode, callerId, callerName, reason, urgentId, instanceId,
            forcedQuiet = plan.quietNotice,
            allowFullScreen = plan.fullScreen,
        )
        if (plan.floatCard && postOwnerCard(n)) {
            val quietCopy = n.copy(forcedQuiet = true, allowFullScreen = false)
            ownerNotice = quietCopy
            postOwnerNotice(quietCopy, quiet = true)
            return
        }
        ownerNotice = n
        postOwnerNotice(n, quiet = n.forcedQuiet || OwnerRing.callScreenShows(instanceId))
        if (plan.launchScreen) launchOwnerCallUi(mode, callerId, callerName, reason, urgentId, instanceId)
    }

    /** Bageo's floating card for the owner's ring: "take it" and "let the AI handle it"; a tap opens the call screen. */
    private fun postOwnerCard(n: OwnerNotice): Boolean {
        val urgent = n.mode == "urgent_prompt"
        val (title, text) = ownerNoticeLines(n)
        val open = PendingIntent.getActivity(
            this,
            200,
            ownerCallIntent(n.mode, n.callerId, n.callerName, n.reason, n.urgentId, n.instanceId),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val actions = if (urgent) {
            listOf(
                standaloneString("sa_btn_takeover_now", "Take over call") to
                    takeoverScreenPi(201, n.urgentId, n.callerId, n.instanceId, n.callerName),
                standaloneString("sa_btn_let_ai_handle", "Let AI take a message") to
                    serviceActionPi(ACTION_DECLINE_URGENT, 202, n.urgentId),
            )
        } else {
            val answer = standaloneString("sa_btn_answer", "Answer") to OwnerRing.callScreenAction(
                this,
                203,
                OwnerRing.DO_ANSWER_WHITELIST,
                n.callerId,
                n.callerName,
                instanceId = n.instanceId,
                reason = n.reason,
            )
            val second = if (!CallScreenRules.isAiUnavailable(n.reason)) {
                standaloneString("sa_btn_hand_ai", "Send to AI") to
                    serviceActionPi(ACTION_WHITELIST_HAND_AI, 204, instanceId = n.instanceId)
            } else {
                standaloneString("sa_btn_hangup", "Hang up") to
                    serviceActionPi(ACTION_WHITELIST_REJECT, 205, instanceId = n.instanceId)
            }
            listOf(answer, second)
        }
        val event = if (urgent) NotifyEvent.URGENT else NotifyEvent.IMPORTANT_CALL
        val drawn = FloatEvents.post(this, FloatEventCard(event, title, text, actions, open, key = OWNER_CARD_KEY))
        Log.i(TAG, "owner ring float card drawn=$drawn")
        return drawn
    }

    /** Title and line of the owner-call card: what kind of call, then who (and the urgent reason). */
    private fun ownerNoticeLines(n: OwnerNotice): Pair<String, String> {
        val display = n.callerName.ifBlank {
            if (n.callerId.isNotBlank()) LiveText.formatNumber(n.callerId, Prefs.lastSimCountry(this).ifBlank { null }) else ""
        }.ifBlank { standaloneString("sa_incoming_title", "Incoming call") }
        val urgent = n.mode == "urgent_prompt"
        val title = when {
            urgent -> standaloneString("sa_notif_urgent_title", "Urgent call")
            CallScreenRules.isAiUnavailable(n.reason) -> Prefs.localized(this).getString(R.string.owner_ring_ai_unavailable)
            else -> standaloneString("sa_notif_whitelist_title", "Priority call")
        }
        val text = if (urgent && n.reason.isNotBlank()) "$display · ${n.reason}" else display
        return title to text
    }

    /**
     * The call screen came up or left ([OwnerRing.setCallScreenShowing]): the owner-call notice
     * goes quiet while the screen shows its call (its banner would cover the screen's buttons)
     * and gets the banner back once it does not (not while the screen is off).
     */
    private fun relocalizeNotices() {
        NotifyPolicy.relocalizeChannels(this)
        if (Prefs.isAiCallEnabled(this) || callActive) updateNotification()
        LiveCallHub.refresh()
        ownerNotice?.let { postOwnerNotice(it, ownerNoticeQuiet, relabel = true) }
        val shown = try {
            getSystemService(NotificationManager::class.java)?.activeNotifications?.any { it.id == NOTIF_INFO_ID } == true
        } catch (_: Exception) {
            false
        }
        if (uplinkMissingNotified && shown) postUplinkMissing()
    }

    private fun refreshOwnerNotice() {
        val n = ownerNotice ?: return
        if (n.forcedQuiet) return
        val quiet = OwnerRing.callScreenShows(n.instanceId)
        if (quiet == ownerNoticeQuiet || (!quiet && !OwnerRing.screenInUse(this))) return
        postOwnerNotice(n, quiet)
    }

    /** Post the owner-call notice [n]; [quiet]: silent, in the shade only, no banner or full-screen screen. */
    private fun postOwnerNotice(n: OwnerNotice, quiet: Boolean, relabel: Boolean = false) {
        val mode = n.mode
        val callerId = n.callerId
        val callerName = n.callerName
        val reason = n.reason
        val urgentId = n.urgentId
        val instanceId = n.instanceId
        val nm = getSystemService(NotificationManager::class.java)
        val ownerEvent = if (mode == "urgent_prompt") NotifyEvent.URGENT else NotifyEvent.IMPORTANT_CALL
        val chId = if (quiet) OwnerRing.quietCallChannel(this) else NotifyPolicy.channel(this, ownerEvent)
        val intent = ownerCallIntent(mode, callerId, callerName, reason, urgentId, instanceId)
        val fullScreenPi = PendingIntent.getActivity(
            this,
            200,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val display = callerName.ifBlank {
            if (callerId.isNotBlank()) LiveText.formatNumber(callerId, Prefs.lastSimCountry(this).ifBlank { null }) else ""
        }.ifBlank { standaloneString("sa_incoming_title", "Incoming call") }
        // The AI cannot take calls now: the call just rings for the owner (no "important call", no "hand to AI").
        val aiUnavailable = mode != "urgent_prompt" && CallScreenRules.isAiUnavailable(reason)
        val titlePrefix = when {
            mode == "urgent_prompt" -> standaloneString("sa_notif_urgent_title", "Urgent call")
            aiUnavailable -> Prefs.localized(this).getString(R.string.owner_ring_ai_unavailable)
            else -> standaloneString("sa_notif_whitelist_title", "Priority call")
        }
        val urgent = mode == "urgent_prompt"
        val body = when {
            urgent && reason.isNotBlank() -> reason
            callerId.isNotBlank() && callerId != display -> LiveText.formatNumber(callerId, Prefs.lastSimCountry(this).ifBlank { null })
            else -> null
        }
        val trayStyle = NotifyPolicy.settings(this).events[ownerEvent]?.style == "tray"
        val b = NotificationCompat.Builder(this, chId)
            .setSmallIcon(if (urgent) BageoStatusIcon.ALERT else BageoStatusIcon.NORMAL)
            .setColor(if (urgent) com.pixelcallai.streamer.live.CapsuleTint.URGENT.argb else BageoStatusIcon.accent(this))
            .addExtras(BageoStatusIcon.extras())
            .setContentTitle(if (body == null) titlePrefix else display)
            .setSubText(if (body == null) null else titlePrefix)
            .setContentText(body ?: display)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body ?: display))
            .setPriority(if (quiet || trayStyle) NotificationCompat.PRIORITY_LOW else NotificationCompat.PRIORITY_MAX)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setContentIntent(fullScreenPi)
            .setAutoCancel(false)
            .setOngoing(true)
            .setOnlyAlertOnce(quiet || relabel)
        if (!quiet && !relabel && n.allowFullScreen) b.setFullScreenIntent(fullScreenPi, true)
        if (mode == "urgent_prompt") {
            b.addAction(
                android.R.drawable.ic_menu_call,
                standaloneString("sa_btn_takeover_now", "Take over call"),
                takeoverScreenPi(201, urgentId, callerId, instanceId, callerName),
            )
            b.addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                standaloneString("sa_btn_let_ai_handle", "Let AI take a message"),
                serviceActionPi(ACTION_DECLINE_URGENT, 202, urgentId),
            )
        } else {
            b.addAction(
                android.R.drawable.ic_menu_call,
                standaloneString("sa_btn_answer", "Answer"),
                OwnerRing.callScreenAction(
                    this,
                    203,
                    OwnerRing.DO_ANSWER_WHITELIST,
                    callerId,
                    callerName,
                    instanceId = instanceId,
                    reason = reason,
                ),
            )
            if (!aiUnavailable) {
                b.addAction(
                    android.R.drawable.ic_menu_manage,
                    standaloneString("sa_btn_hand_ai", "Send to AI"),
                    serviceActionPi(ACTION_WHITELIST_HAND_AI, 204, instanceId = instanceId),
                )
            }
            b.addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                standaloneString("sa_btn_hangup", "Hang up"),
                serviceActionPi(ACTION_WHITELIST_REJECT, 205, instanceId = instanceId),
            )
        }
        NotifyPolicy.decorate(this, b, ownerEvent)
        // Banner to quiet: a new post, since an update can leave the banner up.
        val drop = quiet && !ownerNoticeQuiet
        ownerNoticeQuiet = quiet
        try {
            if (drop) nm.cancel(NOTIF_OWNER_CALL_ID)
            nm.notify(NOTIF_OWNER_CALL_ID, b.build())
        } catch (e: Exception) {
            Log.w(TAG, "owner call notice failed: ${e.message}")
        }
    }

    private fun cancelOwnerCallNotification() {
        ownerNotice = null
        ownerNoticeQuiet = false
        FloatEvents.dismiss(OWNER_CARD_KEY)
        try {
            getSystemService(NotificationManager::class.java)?.cancel(NOTIF_OWNER_CALL_ID)
        } catch (_: Exception) {
        }
    }

    companion object {
        const val ACTION_START = "com.pixelcallai.streamer.START"
        const val ACTION_STOP = "com.pixelcallai.streamer.STOP"
        const val ACTION_SET_ENABLED = "com.pixelcallai.streamer.SET_ENABLED"
        const val ACTION_SMOKE_CONNECT = "com.pixelcallai.streamer.SMOKE_CONNECT"
        const val ACTION_CALL_RINGING = "com.pixelcallai.streamer.CALL_RINGING"
        const val ACTION_CALL_ACTIVE = "com.pixelcallai.streamer.CALL_ACTIVE"
        const val ACTION_CALL_ENDED = "com.pixelcallai.streamer.CALL_ENDED"
        const val ACTION_OWNER_TAKEOVER = "com.pixelcallai.streamer.OWNER_TAKEOVER"
        const val ACTION_DECLINE_URGENT = "com.pixelcallai.streamer.DECLINE_URGENT"
        const val ACTION_WHITELIST_ANSWER = "com.pixelcallai.streamer.WHITELIST_ANSWER"
        const val ACTION_WHITELIST_HAND_AI = "com.pixelcallai.streamer.WHITELIST_HAND_AI"
        const val ACTION_WHITELIST_REJECT = "com.pixelcallai.streamer.WHITELIST_REJECT"
        const val ACTION_OWNER_HANGUP = "com.pixelcallai.streamer.OWNER_HANGUP"
        const val ACTION_REFRESH_NOTIF = "com.pixelcallai.streamer.REFRESH_NOTIF"
        const val ACTION_SWITCH_TO_NORMAL = "com.pixelcallai.streamer.SWITCH_TO_NORMAL"
        /** Standalone normal phone: the console came on screen ([onConsoleVisible]). */
        const val ACTION_CONSOLE_VISIBLE = "com.pixelcallai.streamer.CONSOLE_VISIBLE"
        const val ACTION_REMIND = "com.pixelcallai.streamer.REMIND"
        const val EXTRA_REMIND_AT = "remind_at_ms"
        /** Kept this long after the reminder's time, and after each text asked for. */
        private const val REMIND_LINGER_MS = 90_000L
        const val EXTRA_URGENT_ID = "urgent_id"
        /** The call a call-screen or notice button acts on (its instance); that call only. */
        const val EXTRA_BUTTON_CALL = "button_call_instance"
        /** The call screen sent the action: it is already up and is not opened again. */
        const val EXTRA_FROM_SCREEN = "from_screen"
        /** SilentInCallService rejected a call that rang during another call. */
        const val ACTION_CALL_WAITING_REJECTED = "com.pixelcallai.streamer.CALL_WAITING_REJECTED"
        const val EXTRA_ENABLED = "enabled"
        /** Incoming caller number from screening / InCall (not MSISDN). */
        const val EXTRA_CALLER_ID = "caller_id"
        /** Monotonic Telecom Call instance assigned by [SilentInCallService]. */
        const val EXTRA_CALL_INSTANCE_ID = "call_instance_id"
        /** [ACTION_CALL_WAITING_REJECTED]: the rejected call's number, SIM country and subscription id (-1 = unknown). */
        const val EXTRA_WAITING_CALLER_ID = "waiting_caller_id"
        const val EXTRA_SIM_COUNTRY = "sim_country"
        const val EXTRA_SIM_SUB_ID = "sim_sub_id"
        private const val NO_CALL_INSTANCE = 0L
        private const val NO_PENDING_SERVICE_STOP = 0L
        internal const val RING_SIGNAL_GRACE_MS = 1800L
        private const val NOTIF_ID = 42
        private const val NOTIF_INFO_ID = 43
        private const val NOTIF_OWNER_CALL_ID = 44
        /** The floating card of the owner's ring (style float), closed with its notice. */
        private const val OWNER_CARD_KEY = "owner-call"
        private const val NOTIF_LIVE_HEADS_UP_ID = 49
        private const val LIVE_HEADS_UP_MS = 8_000L
        private const val LIVE_CALL_CHANNEL_ID = "bageo_live_call"
        /** Group of the call notification alone, so Android never bundles it with the summaries. */
        private const val LIVE_CALL_GROUP = "bageo_live_call"
        /** Standalone normal phone: the console link stays up this long after the console left the screen. */
        internal const val CONSOLE_LINK_LINGER_MS = 120_000L
        /** Console gone but the link still needed (AI call in progress): look again this often. */
        private const val CONSOLE_LINK_RECHECK_MS = 15_000L
        private const val CALENDAR_BUSY_WAIT_MS = 30_000L
        /** The AI's call notice with the newest line: rebuilt at most this often. */
        private const val LIVE_NOTICE_GAP_MS = 1_000L
        /** The ring wait looks again this often whether the ring preview's time applies. */
        private const val RING_WAIT_STEP_MS = 250L

        @Volatile
        private var instance: CallAudioService? = null

        @Volatile
        private var ownerFlag = false

        /**
         * The owner has the call (answered it, took it over, or it rings for them). Kept in
         * [CallStateStore] too, so a restart of the app during the call keeps it.
         */
        private var ownerHandlingCallFlag: Boolean
            get() = ownerFlag
            set(value) {
                if (ownerFlag == value) return
                ownerFlag = value
                if (BuildConfig.STANDALONE) CallStateStore.setOwnerHandling(value, SilentInCallService.currentCallKey())
            }

        fun isOwnerHandlingCall(): Boolean = BuildConfig.STANDALONE && ownerHandlingCallFlag

        /**
         * Standalone: [OwnerRing] gave a ringing call to the owner (true), or that call and
         * every other one ended (false). While set, the AI stays off the call.
         */
        fun setOwnerHandlingCall(on: Boolean) {
            if (BuildConfig.STANDALONE) ownerHandlingCallFlag = on
        }

        /**
         * [CallStateStore] matched the call Telecom just handed over after a restart: its
         * saved state applies to it (the owner has it, or it is the AI's own dial).
         */
        internal fun adoptRestoredState(saved: CallStateStore.Saved) {
            if (!BuildConfig.STANDALONE) return
            if (saved.ownerHandling) ownerFlag = true
            if (saved.agentDial != null) {
                agentCallbackPending = true
                instance?.let { svc ->
                    svc.mainHandler.post { CallStateStore.takeRestoredDial()?.let { svc.adoptRestoredDial(it) } }
                }
            }
        }

        /**
         * The ringing call went up without being the call this app sent its answer for
         * ([issuedFor]: its instance, 0 = sent, call not known; null = none sent): someone
         * answered on a headset, in the car or on a watch. [activeInstance] is the call that
         * went up (0 = not known).
         */
        internal fun answeredOutsideBageo(answerScheduled: Boolean, issuedFor: Long?, activeInstance: Long): Boolean =
            answerScheduled &&
                (issuedFor == null || (issuedFor != NO_CALL_INSTANCE && activeInstance != NO_CALL_INSTANCE && activeInstance != issuedFor))

        /** A calendar permission or the calendar to write into may have changed. */
        fun onCalendarAccessChanged() {
            instance?.refreshCalendarSoon()
        }

        /**
         * The emergency call pause began or was ended early ([EmergencyPause]): the agent
         * hears it at once (`status`), and again when the pause runs out.
         */
        fun onEmergencyPauseChanged() {
            if (!BuildConfig.STANDALONE) return
            val svc = instance ?: return
            svc.mainHandler.post {
                svc.sendStatus()
                svc.scheduleEmergencyPauseEnd()
            }
        }

        /**
         * A `place_call` while the emergency call pause lasts ([pauseUntil] non-null) is not
         * dialed: the reason the agent already treats as "wait and dial later" (a call came
         * in), so an errand or call-back is dialed once the pause is over. Null: dial.
         */
        internal fun placeCallRefusalDuringPause(pauseUntil: Long?): String? =
            if (pauseUntil != null) "incoming_call" else null

        /**
         * The last answer retry, a key press that answers whatever call rings, goes out only
         * when that is surely call [target]: a known call, the only one that rings
         * ([onlyTargetRings]; null = the in-call service cannot tell), and not the owner's
         * (an emergency callback, or the hour after an emergency call: [ownersOnlyRings]).
         */
        internal fun keyAnswerAllowed(target: Long, onlyTargetRings: Boolean?, ownersOnlyRings: Boolean): Boolean =
            target != NO_CALL_INSTANCE && onlyTargetRings == true && !ownersOnlyRings

        /**
         * Standalone: Telecom has no call left ([SilentInCallService]): nobody has a call any
         * more, also when this service is not running to see IDLE. A call that rings for the
         * owner through [OwnerRing] is cleared there.
         */
        fun onNoCallsLeft() {
            if (!BuildConfig.STANDALONE) return
            if (!OwnerRing.isHandedToOwner()) ownerHandlingCallFlag = false
            if (instance == null) {
                agentCallbackPending = false
                CallStateStore.clear()
            }
        }

        /**
         * Standalone: call [instanceId] went up while this service still waited to answer the
         * ring, and not as the call it answered (headset, car, watch): the owner's, not the AI's.
         */
        fun isRingAnsweredOutsideBageo(instanceId: Long): Boolean =
            BuildConfig.STANDALONE && !ownerFlag &&
                instance?.let { answeredOutsideBageo(it.answerScheduled, it.answerIssuedFor, instanceId) } == true

        /**
         * Standalone: this service has taken the ringing call (it waits for the agent or
         * answers it) or the AI is on a call. [SilentInCallService] gives a ringing call to
         * the owner when this stays false.
         */
        fun isRingTakenByService(): Boolean =
            instance?.let { it.answerScheduled || it.callActive } == true

        fun isRunning(): Boolean = instance != null

        /** The console is on screen ([onConsoleVisible] / [onConsoleHidden]). */
        @Volatile
        private var consoleVisible = false

        /** [SystemClock.elapsedRealtime] until which the link outlives the console; 0 = not lingering. */
        @Volatile
        private var consoleLinkUntil = 0L

        /**
         * Standalone: the console came on screen (the app's onResume). A normal phone then
         * connects to Bageo so AI calls can be dialed and text replies sent; nothing is
         * muted, the phone app role and the mode stay as they are. AI mode is connected anyway.
         */
        fun onConsoleVisible(ctx: Context) {
            if (!BuildConfig.STANDALONE) return
            consoleVisible = true
            consoleLinkUntil = 0L
            if (Prefs.isAiCallEnabled(ctx)) return
            val app = ctx.applicationContext
            try {
                // The app is in the foreground: a plain start, no notification.
                app.startService(Intent(app, CallAudioService::class.java).setAction(ACTION_CONSOLE_VISIBLE))
            } catch (e: Exception) {
                Log.w(TAG, "console link start failed: ${e.message}")
            }
        }

        /**
         * Standalone: the console left the screen (the app's onPause). A normal phone keeps
         * the link [CONSOLE_LINK_LINGER_MS] longer, and after that until the AI call in
         * progress has ended.
         */
        fun onConsoleHidden(ctx: Context) {
            if (!BuildConfig.STANDALONE) return
            consoleVisible = false
            consoleLinkUntil = SystemClock.elapsedRealtime() + CONSOLE_LINK_LINGER_MS
            if (Prefs.isAiCallEnabled(ctx)) return
            val svc = instance ?: return
            svc.mainHandler.post { svc.scheduleConsoleLinkCheck(CONSOLE_LINK_LINGER_MS) }
        }

        /**
         * Standalone AI mode: the owner dialed a call by hand (from any app). Open the call
         * screen (number, time, speaker, mute, keypad, hang up) and turn the call
         * notification into the owner's call. Runs on [SilentInCallService]'s thread,
         * which Android lets start a screen while it hosts a call.
         */
        fun showOwnCallScreen(ctx: Context, number: String, instanceId: Long = NO_CALL_INSTANCE) {
            if (!BuildConfig.STANDALONE) return
            val intent = Intent().apply {
                setClassName(ctx, "com.pixelcallai.streamer.OwnerCallActivity")
                putExtra("mode", "in_call")
                putExtra("caller_id", number)
                putExtra("caller_name", "")
                putExtra("reason", "")
                putExtra("urgent_id", "")
                putExtra("ai_missed", false)
                putExtra(OwnerRing.EXTRA_CALL, instanceId)
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP,
                )
            }
            try {
                ctx.startActivity(intent)
                Log.i(TAG, "own call: call screen opened")
            } catch (e: Exception) {
                Log.w(TAG, "own call: call screen failed: ${e.message}")
            }
            instance?.let { svc -> svc.mainHandler.post { svc.updateNotification() } }
        }

        /** The home page's state was read again: repost the standing notice if what blocks answering changed. */
        fun recheckAnswerReadiness() {
            if (!BuildConfig.STANDALONE) return
            instance?.let { svc ->
                svc.mainHandler.post {
                    if (Prefs.isAiCallEnabled(svc) && !svc.callActive && !ownerHandlingCallFlag &&
                        AnswerReadiness.firstGap(svc) != svc.postedGap
                    ) {
                        svc.updateNotification()
                    }
                }
            }
        }

        fun isLiveAiCallActive(): Boolean =
            BuildConfig.STANDALONE && (instance?.let { it.callActive && !ownerHandlingCallFlag } == true)

        /**
         * Combine legacy `TelephonyManager.callState` with direct [SilentInCallService]
         * Telecom state. Either source already `OFFHOOK` wins: VoWiFi / a secondary eSIM
         * can leave `TelephonyManager` on `RINGING` for a moment after Telecom connects,
         * and that lag must not drop `ACTION_CALL_ACTIVE`. Otherwise either source
         * `RINGING` wins. Idle or unknown falls through to [tmState], then [telecomState].
         */
        internal fun resolveEffectiveCallState(tmState: Int?, telecomState: Int?): Int? {
            if (tmState == TelephonyManager.CALL_STATE_OFFHOOK ||
                telecomState == TelephonyManager.CALL_STATE_OFFHOOK
            ) {
                return TelephonyManager.CALL_STATE_OFFHOOK
            }
            if (tmState == TelephonyManager.CALL_STATE_RINGING ||
                telecomState == TelephonyManager.CALL_STATE_RINGING
            ) {
                return TelephonyManager.CALL_STATE_RINGING
            }
            return tmState ?: telecomState
        }

        /**
         * Leave this ring alone (no mute, no scheduled AI answer). An emergency callback
         * ([ownersOnly]) counts on both flavors. The hour-after pause is standalone only.
         */
        internal fun leaveRingForOwner(ownersOnly: Boolean, emergencyPause: Boolean, standalone: Boolean): Boolean =
            ownersOnly || (standalone && emergencyPause)

        /**
         * The AI may answer or decline this ring. An emergency callback is never touched,
         * on either flavor, unless the owner is declining it themselves.
         */
        internal fun aiMayTouchOwnersOnly(ownersOnly: Boolean, byOwner: Boolean = false): Boolean =
            !ownersOnly || byOwner

        internal fun shouldRecoverRingingInWatchdog(
            answerScheduled: Boolean,
            callActive: Boolean,
            ringGivenUp: Boolean,
            ownerHandlingCall: Boolean,
        ): Boolean = !answerScheduled && !callActive && !ringGivenUp && !ownerHandlingCall

        /**
         * An IDLE from TelephonyManager that must not end the call handling: Telecom still
         * reports a ringing or connected call, or (no call active yet) an answer is
         * scheduled, Telecom has no call yet, and the ring signal came less than
         * [RING_SIGNAL_GRACE_MS] ago. [sinceRingSignalMs] is Long.MAX_VALUE without a signal.
         */
        internal fun shouldHoldIdleForRing(
            callActive: Boolean,
            answerScheduled: Boolean,
            telecomState: Int?,
            telecomHasCalls: Boolean,
            sinceRingSignalMs: Long,
        ): Boolean {
            if (telecomState == TelephonyManager.CALL_STATE_RINGING ||
                telecomState == TelephonyManager.CALL_STATE_OFFHOOK
            ) {
                return true
            }
            if (callActive || !answerScheduled || telecomHasCalls) return false
            return sinceRingSignalMs in 0 until RING_SIGNAL_GRACE_MS
        }

        private fun startCallServiceCompat(ctx: Context, intent: Intent) {
            val app = ctx.applicationContext
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    app.startForegroundService(intent)
                } else {
                    app.startService(intent)
                }
            } catch (e: Exception) {
                Log.w(TAG, "startForegroundService(${intent.action}) failed: ${e.message}")
                try {
                    app.startService(intent)
                } catch (_: Exception) {
                }
            }
        }

        /** A call screen button: acts on call [instanceId] only; [fromScreen] = the screen is already up. */
        private fun screenAction(ctx: Context, action: String, instanceId: Long, fromScreen: Boolean): Intent =
            Intent(ctx, CallAudioService::class.java).setAction(action).apply {
                if (instanceId != NO_CALL_INSTANCE) putExtra(EXTRA_BUTTON_CALL, instanceId)
                if (fromScreen) putExtra(EXTRA_FROM_SCREEN, true)
            }

        /**
         * The owner takes call [instanceId] over. The app's own live call view names no call
         * (0, not [fromScreen]): it shows the AI's call at the moment of the tap, so that is
         * the call. A call screen or notice that names no call takes nothing over.
         */
        fun requestOwnerTakeover(
            ctx: Context,
            urgentId: String? = null,
            instanceId: Long = NO_CALL_INSTANCE,
            fromScreen: Boolean = false,
        ) {
            if (!BuildConfig.STANDALONE) return
            val target = if (instanceId == NO_CALL_INSTANCE && !fromScreen) {
                instance?.aiCallNow() ?: NO_CALL_INSTANCE
            } else {
                instanceId
            }
            val i = screenAction(ctx, ACTION_OWNER_TAKEOVER, target, fromScreen)
            if (!urgentId.isNullOrBlank()) i.putExtra(EXTRA_URGENT_ID, urgentId)
            startCallServiceCompat(ctx, i)
        }

        fun declineUrgentPrompt(ctx: Context, urgentId: String) {
            if (!BuildConfig.STANDALONE) return
            startCallServiceCompat(
                ctx,
                Intent(ctx, CallAudioService::class.java)
                    .setAction(ACTION_DECLINE_URGENT)
                    .putExtra(EXTRA_URGENT_ID, urgentId),
            )
        }

        fun answerWhitelistForOwner(ctx: Context, instanceId: Long = NO_CALL_INSTANCE, fromScreen: Boolean = false) {
            if (!BuildConfig.STANDALONE) return
            startCallServiceCompat(ctx, screenAction(ctx, ACTION_WHITELIST_ANSWER, instanceId, fromScreen))
        }

        fun handWhitelistToAi(ctx: Context, instanceId: Long = NO_CALL_INSTANCE) {
            if (!BuildConfig.STANDALONE) return
            startCallServiceCompat(ctx, screenAction(ctx, ACTION_WHITELIST_HAND_AI, instanceId, fromScreen = true))
        }

        fun rejectWhitelistForOwner(ctx: Context, instanceId: Long = NO_CALL_INSTANCE) {
            if (!BuildConfig.STANDALONE) return
            startCallServiceCompat(ctx, screenAction(ctx, ACTION_WHITELIST_REJECT, instanceId, fromScreen = true))
        }

        fun hangupActiveCall(ctx: Context, instanceId: Long = NO_CALL_INSTANCE) {
            if (!BuildConfig.STANDALONE) return
            startCallServiceCompat(ctx, screenAction(ctx, ACTION_OWNER_HANGUP, instanceId, fromScreen = true))
        }

        /** The call screen came up or left: the owner-call notice follows ([refreshOwnerNotice]). */
        fun onCallScreenChanged() {
            val s = instance ?: return
            s.mainHandler.post { s.refreshOwnerNotice() }
        }

        /** The app language changed: the notices already on screen are posted again in it. */
        fun relocalizeNotices(ctx: Context) {
            if (!BuildConfig.STANDALONE) return
            val s = instance
            if (s == null) {
                refreshNotification(ctx)
                return
            }
            s.mainHandler.post { s.relocalizeNotices() }
        }

        fun refreshNotification(ctx: Context) {
            if (!BuildConfig.STANDALONE) return
            if (!Prefs.isAiCallEnabled(ctx)) return
            startCallServiceCompat(ctx, Intent(ctx, CallAudioService::class.java).setAction(ACTION_REFRESH_NOTIF))
        }

        fun ensureArmed(ctx: Context) {
            val app = ctx.applicationContext
            val svc = Intent(app, CallAudioService::class.java).setAction(ACTION_START)
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    app.startForegroundService(svc)
                } else {
                    app.startService(svc)
                }
            } catch (e: Exception) {
                Log.w(TAG, "ensureArmed failed: ${e.message}")
                try {
                    app.startService(svc)
                } catch (_: Exception) {
                }
            }
        }

        /**
         * Ring preview "Decline" ([LiveCallHub]): only while call [instanceId] still rings for the AI.
         * False when nothing was declined (the service is not running, the phone refused): the
         * preview stays. Off the main thread (the web page's bridge) the service's thread declines
         * it, and a decline that did not work brings the preview back ([LiveCallHub.rejectFailed]).
         */
        fun liveReject(ctx: Context, instanceId: Long): Boolean {
            if (!BuildConfig.STANDALONE) return false
            val svc = instance ?: return false
            if (!svc.answerScheduled && svc.liveAnswerRetry == NO_CALL_INSTANCE) return false
            if (Looper.myLooper() == Looper.getMainLooper()) return svc.performLiveReject(instanceId)
            return svc.mainHandler.post {
                if (!svc.performLiveReject(instanceId)) LiveCallHub.rejectFailed(svc, instanceId)
            }
        }

        /**
         * Ring preview "Answer": the owner picks call [instanceId] up now. Like [liveReject]: false
         * when it was not picked up (the preview stays and says so); off the main thread a pick-up
         * that did not work brings the preview back ([LiveCallHub.answerFailed]).
         */
        fun liveAnswer(ctx: Context, instanceId: Long): Boolean {
            if (!BuildConfig.STANDALONE) return false
            val svc = instance ?: return false
            if (!svc.answerScheduled && svc.liveAnswerRetry == NO_CALL_INSTANCE) return false
            if (Looper.myLooper() == Looper.getMainLooper()) {
                return svc.performLiveAnswer(instanceId).also { svc.armWatcher() }
            }
            return svc.mainHandler.post {
                if (!svc.performLiveAnswer(instanceId)) LiveCallHub.answerFailed(svc, instanceId)
                svc.armWatcher()
            }
        }

        /** Ring preview "Let AI answer": the ring wait ends now. False when no ring is waiting. */
        fun liveAnswerNow(): Boolean {
            if (!BuildConfig.STANDALONE) return false
            val svc = instance ?: return false
            if (!svc.answerScheduled || svc.callActive) return false
            svc.answerNowSignal.complete(Unit)
            return true
        }

        private var onLabel: ((String, String) -> Unit)? = null

        /** The open page paints the same label without waiting for the next poll. */
        fun setOnLabel(listener: ((String, String) -> Unit)?) {
            onLabel = listener
        }

        fun emitLabel(id: String, label: String) {
            if (id.isEmpty()) return
            onLabel?.invoke(id, label)
        }

        /**
         * Close this call's short label here and tell the agent, so the web
         * page and the other phone screens hide it too. Scam shows once more.
         */
        fun dismissLabel(callId: String, tag: String) {
            if (callId.isEmpty() || tag.isEmpty()) return
            VerdictBanner.dismiss(callId, tag)
            emitLabel(callId, "")
            LiveCallHub.refresh()
            val json = org.json.JSONObject()
                .put("type", "label_dismiss")
                .put("call_id", callId)
                .put("tag", tag)
                .toString()
            sendLiveControl(json)
        }

        /** A live message for the agent (`owner_note`) on the control connection. False when it is not open. */
        fun sendLiveControl(json: String): Boolean {
            if (!BuildConfig.STANDALONE) return false
            val client = instance?.controlClient ?: return false
            return try {
                client.sendEvent(org.json.JSONObject(json))
            } catch (_: Exception) {
                false
            }
        }
        private const val TAG = "CallAudioService"
        /**
         * Max ring wait for the agent's CONTROL_IDLE connection. Not up by then: the call
         * is not answered (it rings on to the carrier's missed call / voicemail).
         * The agent starts talking only after the media hello.
         */
        private const val AGENT_READY_TIMEOUT_MS = 12_000L
        /** Ring time when the agent sends no `answer_plan` (about one ring). */
        private const val DEFAULT_ANSWER_RING_MS = 3_000L
        private const val MAX_ANSWER_RING_MS = 8_000L
        private const val ANSWER_PLAN_WAIT_MS = 500L
        /** After the last answer attempt: still ringing this much later → the call goes to the owner. */
        private const val ANSWER_GIVE_UP_MS = 1_500L
        /** Longest wait after RINGING for SilentInCallService to store this call's number and SIM. */
        private const val CALL_INFO_WAIT_MS = 150L
        private const val CALL_INFO_POLL_MS = 10L
        /** OFFHOOK direction unknown (InCallService not bound yet): ask again this often. */
        private const val OUTGOING_CHECK_ATTEMPTS = 4
        private const val OUTGOING_CHECK_RETRY_MS = 50L
        /** A `place_call` that has not reached DIALING/OFFHOOK by then is forgotten. */
        private const val OUTBOUND_DIAL_TIMEOUT_MS = 30_000L
        /** Media connection down this long during a call → the call is ended. */
        private const val MEDIA_LOST_HANGUP_MS = 3_000L
        private const val REJECT_RETRY_MS = 3_000L

        /** `incoming_cancel` reasons the agent knows (its `ring_cancel` reasons). */
        private const val CANCEL_CALLER_HANGUP = "caller_hangup"
        private const val CANCEL_REJECTED = "rejected"
        private const val CANCEL_OWNER_ANSWERED = "owner_answered"
        private const val CANCEL_ERROR = "error"
        /** Longest wait for Telecom's disconnect cause before `call_end` goes without it. */
        private const val DISCONNECT_CAUSE_WAIT_MS = 600L
        private const val DISCONNECT_CAUSE_POLL_MS = 50L
        /** Cache folder where earlier versions kept the AI's voice of every call. */
        private const val OLD_VOICE_COPY_DIR = "tts_pcm"
        private const val MAX_PENDING_CONTROL_MESSAGES = 10
        /** Minimal settle after OFFHOOK before inject open (the agent owns any greeting delay). */
        private const val OFFHOOK_SETTLE_MS = 50L
        private const val CALL_STATE_WATCHDOG_MS = 250L
        private const val SERVICE_STOP_RESTORE_TIMEOUT_MS = 30_000L
        /**
         * After inject start, wait this many ms before local menu inject (only if LOCAL_MENU on).
         */
        private const val LOCAL_MENU_DELAY_MS = 50L

        /** The agent's `place_call` is being dialed or is up (read by [SilentInCallService]). */
        @Volatile
        private var agentCallbackPending = false

        /** True while a call the agent asked for is pending; such a call is not "dialed by hand". */
        fun isAgentCallbackPending(): Boolean = agentCallbackPending

        @Volatile
        private var anyCallBusy = false

        /** True while RINGING, OFFHOOK, or outbound dial is in progress (used to mute console preview audio). */
        fun isAnyCallBusy(): Boolean = anyCallBusy

        /**
         * Whether an OFFHOOK call gets the AI. [ownCall] = dialed by hand (stored per call
         * by SilentInCallService; an agent callback is false); null = InCallService does
         * not know the call yet. A call this app just answered after it rang is incoming
         * even when a `place_call` is still pending ([agentCallback] is ignored then). An
         * emergency call ([emergency], [CallSafety.isOwnersOnly]) is always the owner's.
         */
        internal fun classifyOffhook(
            agentCallback: Boolean,
            answeredRing: Boolean,
            ownCall: Boolean?,
            emergency: Boolean = false,
        ): OffhookKind =
            when {
                emergency -> OffhookKind.OWN
                answeredRing -> OffhookKind.AI
                agentCallback -> OffhookKind.AI
                ownCall == true -> OffhookKind.OWN
                ownCall == false -> OffhookKind.AI
                else -> OffhookKind.UNKNOWN
            }

        /** A `place_call` still waiting for DIALING/OFFHOOK must be dropped when a call rings. */
        internal fun shouldCancelPendingForRing(pendingCallId: String?, dialed: Boolean): Boolean =
            !pendingCallId.isNullOrBlank() && !dialed

        /**
         * This OFFHOOK is the call the agent placed.
         * Android 10 and newer: not a just-answered ring, and [systemOutgoing] is true
         * (`Call.Details.getCallDirection()`). Older: the pending `place_call`, but never
         * a just-answered ring. [systemOutgoing] null means the direction is not known yet.
         */
        internal fun isAgentOutboundCall(
            answeredRing: Boolean,
            pendingOutbound: Boolean,
            systemOutgoing: Boolean?,
            sdkInt: Int,
        ): Boolean {
            if (answeredRing || !pendingOutbound) return false
            return if (sdkInt >= Build.VERSION_CODES.Q) systemOutgoing == true else true
        }
    }

    /** Play `assets/ivr_wait.wav` once per call into uplink. */
    private fun startLocalWait(
        source: String,
        generation: Long,
        callInstanceId: Long,
        inj: UplinkInjector,
    ) {
        if (!isSessionCurrent(generation, callInstanceId)) return
        if (localWaitPlayedThisCall) {
            Log.i(TAG, "startLocalWait ignored — already played this call")
            return
        }
        localWaitPlayedThisCall = true
        if (!isSessionCurrent(generation, callInstanceId)) {
            Log.w(TAG, "startLocalWait skipped no injector source=$source")
            dropAgentPcm = false
            return
        }
        localWaitJob?.cancel()
        localWaitJob = scope.launch {
            val pcm = LocalMenuPlayer.loadWaitPcm(this@CallAudioService)
            if (!isSessionCurrent(generation, callInstanceId)) return@launch
            if (pcm.isEmpty()) {
                Log.w(TAG, "local wait asset empty source=$source")
                localWaitPlaying = false
                dropAgentPcm = false
                return@launch
            }
            localMenuPlaying = false
            inj.clearPending()
            if (!isSessionCurrent(generation, callInstanceId)) return@launch
            localWaitPlaying = true
            dropAgentPcm = true // block any agent PCM for the entire wait
            Log.i(TAG, "local wait ONCE source=$source bytes=${pcm.size}")
            try {
                inj.awaitRouteReady(1500)
                if (!isSessionCurrent(generation, callInstanceId)) return@launch
                LocalMenuPlayer.playInto(
                    inj,
                    pcm,
                    { !isSessionCurrent(generation, callInstanceId) || !localWaitPlaying },
                    "wait",
                )
            } finally {
                if (isSessionCurrent(generation, callInstanceId)) {
                    localWaitPlaying = false
                    dropAgentPcm = false
                }
            }
            Log.i(TAG, "local wait done source=$source")
        }
    }
}

private fun CallAudioService.deviceSerial(): String {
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
