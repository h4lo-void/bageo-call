// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.KeyguardManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import com.pixelcallai.streamer.BageoStatusIcon
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.CallAudioService
import com.pixelcallai.streamer.SilentInCallService
import org.json.JSONObject
import java.security.SecureRandom
import java.util.Locale
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ConcurrentHashMap

/**
 * The one live state of the call on screen (plan 3.5). Agent frames come in on the control
 * connection; every screen (web page, preview, floating window, notification) reads [state]
 * and acts through [act]. Listeners run on the main thread.
 */
object LiveCallHub {
    private const val TAG = "LiveCallHub"
    private const val TICK_MS = 1_000L
    private const val PUBLISH_GAP_MS = 100L
    private const val RING_NOTICE_ID = 48
    private const val REPLAY_LIVE_NOTICE_ID = 50
    private const val RING_CHANNEL_ID = "bageo_ring_preview"

    private val lock = Any()
    private val random = SecureRandom()
    private val core = LiveHubCore { System.currentTimeMillis() }
    private val engine = LiveHubEngine(core, ServiceHost, { System.currentTimeMillis() }) { newNid() }
    private val listeners = CopyOnWriteArrayList<(LiveState?) -> Unit>()
    private val shown = ConcurrentHashMap<SurfaceKind, Boolean>()
    private val main by lazy { Handler(Looper.getMainLooper()) }

    @Volatile
    private var appCtx: Context? = null

    @Volatile
    private var publishPosted = false

    @Volatile
    private var lastPublishAt = 0L

    @Volatile
    private var ticking = false

    /** Replay only: show the ring preview even when the setting is off (to check the screen). */
    @Volatile
    private var replayPreview = false

    /** Replay only: skip Android 16 promotion to verify the non-promoted fallback route on API 36. */
    @Volatile
    private var replaySkipPromote = false

    private var ringNoticeFor: String? = null
    private var replayLiveNoticeKey: String? = null
    private var promoDismissedFor: String? = null

    @Volatile
    var lastEnhanced: Enhanced = Enhanced(promoted = false)
        private set

    fun onAgentFrame(ctx: Context, frame: JSONObject) {
        if (!BuildConfig.STANDALONE) return
        ingestText(ctx, frame.toString(), fromReplay = false)
    }

    /** One line of the golden file, from [LiveReplayReceiver]. */
    fun replayFrame(ctx: Context, line: String, forcePreview: Boolean, skipPromote: Boolean = false) {
        if (!BuildConfig.STANDALONE) return
        ingestText(ctx, line, fromReplay = true, forcePreview = forcePreview, skipPromote = skipPromote)
    }

    private fun ingestText(
        ctx: Context,
        text: String,
        fromReplay: Boolean,
        forcePreview: Boolean = false,
        skipPromote: Boolean = false,
    ) {
        remember(ctx)
        // A real frame ends any replay's forced preview or skip-promote simulation.
        replayPreview = fromReplay && forcePreview
        replaySkipPromote = fromReplay && skipPromote
        val (changed, labels) = try {
            synchronized(lock) {
                core.previewRing = previewRing(ctx)
                val before = core.uiLabels
                val c = core.ingest(text, fromReplay, ringingInstance())
                c to core.uiLabels?.takeIf { it !== before }?.labels
            }
        } catch (e: Exception) {
            Log.w(TAG, "live frame dropped: ${e.javaClass.simpleName}")
            return
        }
        if (labels != null) {
            try {
                NotifyPolicy.onUiLabels(ctx, labels)
            } catch (e: Exception) {
                Log.w(TAG, "channel names not updated: ${e.javaClass.simpleName}")
            }
        }
        if (changed) publish()
    }

    fun state(): LiveState? = synchronized(lock) { core.state }

    /** Paint again. A label closed on another screen does not change the transcript. */
    fun refresh() {
        publish()
    }

    /** The state on screen comes from the replay file (no call behind it). */
    fun isReplay(): Boolean = synchronized(lock) { core.replay }

    /** Replay only: simulate non-promoted Android < 16 behavior on an Android 16 device. */
    fun isReplaySkipPromote(): Boolean = isReplay() && replaySkipPromote

    fun addListener(l: (LiveState?) -> Unit) {
        listeners.addIfAbsent(l)
    }

    fun removeListener(l: (LiveState?) -> Unit) {
        listeners.remove(l)
    }

    fun act(ctx: Context, a: LiveAction): Boolean {
        if (!BuildConfig.STANDALONE) return false
        remember(ctx)
        val ok = try {
            synchronized(lock) {
                if (a == LiveAction.DismissPromo) promoDismissedFor = core.state?.call
                engine.act(a)
            }
        } catch (e: Exception) {
            Log.w(TAG, "live action ${a.javaClass.simpleName} failed: ${e.javaClass.simpleName}")
            false
        }
        Log.i(TAG, "live action ${a.javaClass.simpleName} ok=$ok")
        publish()
        return ok
    }

    fun surfaceShown(kind: SurfaceKind, shown: Boolean) {
        this.shown[kind] = shown
        publish()
    }

    fun isSurfaceShown(kind: SurfaceKind): Boolean = shown[kind] == true

    /** The owner swiped the promoted notification away for this call ([LiveAction.DismissPromo]). */
    fun promoDismissed(): Boolean = synchronized(lock) { promoDismissedFor != null && promoDismissedFor == core.state?.call }

    fun onEnhanced(e: Enhanced) {
        lastEnhanced = e
    }

    /**
     * How long a call rings before the AI answers: the agent's own time ([agentDelayMs]), at least
     * [LiveFrames.RING_PREVIEW_SECS_MIN] while the preview is on (from the start: the preview's own
     * ring comes moments after the agent's time, too late for a call set to be answered at once).
     */
    fun ringMs(ctx: Context, agentDelayMs: Long): Long {
        if (!BuildConfig.STANDALONE) return agentDelayMs
        return previewRing(ctx)?.invoke(agentDelayMs) ?: agentDelayMs
    }

    /**
     * The phone could not decline the ring of call [instanceId] after the preview had closed for
     * it: the ring comes back with "could not decline" and the call goes on as planned.
     */
    fun rejectFailed(ctx: Context, instanceId: Long) {
        if (!BuildConfig.STANDALONE) return
        remember(ctx)
        val changed = synchronized(lock) { core.undoReject(instanceId) }
        Log.i(TAG, "live decline not done, ring shown again=$changed")
        if (changed) publish()
    }

    /** Same for "Answer": the phone could not pick call [instanceId] up, so the ring comes back with "could not pick up". */
    fun answerFailed(ctx: Context, instanceId: Long) {
        if (!BuildConfig.STANDALONE) return
        remember(ctx)
        val changed = synchronized(lock) { core.undoAnswer(instanceId) }
        Log.i(TAG, "live pick-up not done, ring shown again=$changed")
        if (changed) publish()
    }

    internal fun applyTranslations(ctx: Context, call: String, got: List<Triple<String, String, String>>) {
        remember(ctx)
        val changed = synchronized(lock) { core.applyTranslations(call, got) }
        if (changed) publish()
    }

    /** Label [key] (no `n_live_` prefix) in the app's UI language first (all 72 languages are bundled), then call labels. */
    fun label(ctx: Context, key: String): String {
        val lc = com.pixelcallai.streamer.Prefs.localized(ctx)
        val lpId = lc.resources.getIdentifier("lp_$key", "string", ctx.packageName)
        if (lpId != 0) return lc.getString(lpId)
        val ovName = when (key) {
            "note_send_failed" -> "ov_note_failed"
            "note_dropped_stall", "note_dropped_other" -> "ov_note_dropped"
            else -> "ov_$key"
        }
        val ovId = lc.resources.getIdentifier(ovName, "string", ctx.packageName)
        if (ovId != 0) return lc.getString(ovId)
        state()?.labels?.get(key)?.takeIf { it.isNotBlank() }?.let { return it }
        try {
            NotifySettingsStore.label(NotifySettingsStore.kv(ctx), key)?.let { return it }
        } catch (_: Exception) {
        }
        return key
    }

    /**
     * Third-party words (lines, the last call) stay off a locked screen unless the owner allows
     * them: `lock=full` shows them, `hidden` never, `system` follows the phone's private-content setting.
     * [screenOff]: the screen just went off, so count the phone as locked before the keyguard says so.
     */
    fun contentHiddenOnLock(ctx: Context, screenOff: Boolean = false): Boolean {
        val km = ctx.getSystemService(KeyguardManager::class.java) ?: return false
        if (!screenOff && !km.isKeyguardLocked) return false
        val lock = try {
            NotifyPolicy.settings(ctx).events[NotifyEvent.AI_LIVE]?.lock ?: "system"
        } catch (_: Exception) {
            "system"
        }
        return when (lock) {
            "full" -> false
            "hidden" -> true
            else -> {
                val cr = ctx.contentResolver
                val show = Settings.Secure.getInt(cr, "lock_screen_show_notifications", 1) != 0
                val private = Settings.Secure.getInt(cr, "lock_screen_allow_private_notifications", 1) != 0
                !(show && private)
            }
        }
    }

    private fun previewRing(ctx: Context): ((Long) -> Long)? {
        if (replayPreview) return { LiveFrames.RING_PREVIEW_SECS_REPLAY * 1000L }
        val old = try {
            if (!NotifyPolicy.settings(ctx).ringPreviewOn) return null
            // Read here, not only when the app opens: a call can arrive first.
            // The computer-linked app never adopts, so a missing mark is not 6 seconds.
            NotifySettingsStore.legacyRingSecs(NotifySettingsStore.kv(ctx), previewOn = true, standalone = BuildConfig.STANDALONE)
        } catch (_: Exception) {
            return null
        }
        return { LiveFrames.previewRingMs(it, old) }
    }

    private fun ringingInstance(): Long = try {
        ServiceHost.ringingInstance()
    } catch (_: Exception) {
        0L
    }

    private fun remember(ctx: Context) {
        if (appCtx == null) appCtx = ctx.applicationContext
    }

    private fun newNid(): String {
        val b = ByteArray(4)
        random.nextBytes(b)
        return b.joinToString("") { String.format(Locale.ROOT, "%02x", it.toInt() and 0xFF) }
    }

    /** Listeners and surfaces hear the new state at most every 100 ms (the last state wins). */
    private fun publish() {
        if (publishPosted) return
        publishPosted = true
        val wait = (lastPublishAt + PUBLISH_GAP_MS - System.currentTimeMillis()).coerceAtLeast(0L)
        main.postDelayed({
            publishPosted = false
            lastPublishAt = System.currentTimeMillis()
            deliver()
        }, wait)
    }

    private fun deliver() {
        val ctx = appCtx ?: return
        val s = state()
        for (l in listeners) {
            try {
                l(s)
            } catch (e: Exception) {
                Log.w(TAG, "listener failed: ${e.javaClass.simpleName}")
            }
        }
        for (kind in SurfaceKind.entries) {
            val surface = LiveSurfaces.get(kind) ?: continue
            try {
                surface.render(ctx, s)
            } catch (e: Exception) {
                Log.w(TAG, "surface $kind failed: ${e.javaClass.simpleName}")
            }
        }
        syncRingNotice(ctx, s)
        syncReplayLiveNotice(ctx, s)
        LiveTranslator.onState(ctx, s)
        scheduleTick(s)
    }

    private fun scheduleTick(s: LiveState?) {
        if (s == null || ticking) return
        ticking = true
        main.postDelayed({ tick() }, TICK_MS)
    }

    private fun tick() {
        ticking = false
        val hasCall = try {
            ServiceHost.telecomHasCall()
        } catch (_: Exception) {
            true
        }
        val changed = synchronized(lock) { core.tick(hasCall) }
        if (changed) publish() else scheduleTick(state())
    }

    /**
     * The ring preview while the call rings (the preview is on, the app is not on screen):
     * full screen when the phone is locked or its screen is off, a banner with the three
     * buttons while the phone is in use (Android's rule).
     */
    private fun syncRingNotice(ctx: Context, s: LiveState?) {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        val want = s != null && s.phase == LivePhase.RINGING &&
            (replayPreview || previewRing(ctx) != null) &&
            NotifyPolicy.allOn(ctx) &&
            !isSurfaceShown(SurfaceKind.WEB) &&
            !isSurfaceShown(SurfaceKind.PREVIEW)
        if (!want) {
            if (ringNoticeFor != null) {
                nm.cancel(RING_NOTICE_ID)
                ringNoticeFor = null
            }
            return
        }
        // Posted again when its notice changes (a decline the phone could not do).
        val key = "${s!!.call}|${s.noteNotice.orEmpty()}"
        if (ringNoticeFor == key) return
        ringNoticeFor = key
        // Not opened directly: on a phone in use Android shows the banner, and the owner taps it.
        try {
            nm.notify(RING_NOTICE_ID, ringNotice(ctx, s))
        } catch (e: Exception) {
            Log.w(TAG, "ring preview notice failed: ${e.javaClass.simpleName}")
        }
    }

    /**
     * Replay only: posts an ongoing notification for a replayed AI call so both Android 16's
     * promoted status-bar chip and the non-promoted standard route can be verified without a live call.
     */
    private fun syncReplayLiveNotice(ctx: Context, s: LiveState?) {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        val want = isReplay() && s != null && s.phase == LivePhase.AI_ANSWERING &&
            NotifyPolicy.isOn(ctx, NotifyEvent.AI_LIVE)
        if (!want) {
            if (replayLiveNoticeKey != null) {
                nm.cancel(REPLAY_LIVE_NOTICE_ID)
                replayLiveNoticeKey = null
            }
            return
        }
        val newest = LiveText.newestLine(s!!)
        val lang = com.pixelcallai.streamer.Prefs.appLanguage(ctx)
        val skip = isReplaySkipPromote()
        val key = "${s.call}|${s.lines.size}|${newest?.text.orEmpty()}|${s.verdict?.headline.orEmpty()}|${s.aiSpeaking}|$lang|$skip"
        if (replayLiveNoticeKey == key) return
        replayLiveNoticeKey = key
        try {
            val chId = NotifyPolicy.channel(ctx, NotifyEvent.AI_LIVE)
            val uiRtl = LiveText.isUiRtl(ctx)
            val who = LiveText.callerTitle(ctx, s)
            val status = label(ctx, if (s.aiSpeaking) "ai_speaking" else "ai_listening")
            val recent = s.lines.filter { it.text.isNotBlank() }.takeLast(3).map { line ->
                val speaker = label(ctx, if (line.who == Who.AI) "who_ai" else "who_caller")
                val words = android.text.BidiFormatter.getInstance(uiRtl).unicodeWrap(LiveText.shownText(s, line))
                "$speaker · $words"
            }
            val fields = LiveNoticeText.build(who, status, LiveText.verdictLine(s.verdict), recent)
            val b = NotificationCompat.Builder(ctx, chId)
                .setSmallIcon(BageoStatusIcon.NORMAL)
                .setColor(BageoStatusIcon.accent(ctx))
                .addExtras(BageoStatusIcon.extras())
                .setContentTitle(fields.title)
                .setContentText(fields.contentText)
                .setStyle(NotificationCompat.BigTextStyle().bigText(fields.bigText))
                .setCategory(NotificationCompat.CATEGORY_CALL)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setOngoing(true)
                .setSilent(true)
                .setOnlyAlertOnce(true)
                .setContentIntent(LiveIntents.quickCardPi(ctx, 620))
                .setTimeoutAfter(60_000L)
                .addAction(0, label(ctx, "btn_take_over"), LiveIntents.receiverPi(ctx, LiveIntents.DO_TAKE_OVER, 621))
                .addAction(0, label(ctx, "btn_hangup"), LiveIntents.receiverPi(ctx, LiveIntents.DO_HANGUP, 623))
            if (s.startedAtMs > 0) {
                b.setWhen(s.startedAtMs)
                b.setShowWhen(true)
                b.setUsesChronometer(true)
            }
            fields.subText?.let { b.setSubText(it) }
            NotifyPolicy.applyVisibility(ctx, b, NotifyEvent.AI_LIVE)
            onEnhanced(NotificationEnhancers.enhance(ctx, b, s))
            val built = LiveUpdateEnhancers.promoteNotification(ctx, b.build(), s)
            nm.notify(REPLAY_LIVE_NOTICE_ID, built)
            LiveUpdateEnhancers.onLiveNoticePosted(ctx)
        } catch (e: Exception) {
            Log.w(TAG, "replay live notice failed: ${e.javaClass.simpleName}")
        }
    }

    private fun ringNotice(ctx: Context, s: LiveState): android.app.Notification {
        // Its own high, soundless channel (the AI's ring is already silent): a full-screen notice
        // needs a high channel, and `setSilent` would stop it from showing at all.
        val channel = NotifyPolicy.legacyChannel(
            ctx,
            RING_CHANNEL_ID,
            label(ctx, "evt_ai_live"),
            NotificationManager.IMPORTANCE_HIGH,
            silent = true,
        )
        val who = LiveText.callerTitle(ctx, s)
        val sub = LiveText.callerSubtitle(ctx, s)
        val b = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(ctx)).addExtras(BageoStatusIcon.extras())
            .setContentTitle(who)
            .setContentText(s.noteNotice?.let { label(ctx, it) } ?: sub.ifBlank { label(ctx, "ai_listening") })
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(LiveIntents.previewPi(ctx, 610))
            .setTimeoutAfter((s.ringEndsAtMs - System.currentTimeMillis()).coerceAtLeast(0L) + LiveHubCore.RING_GRACE_MS)
            .addAction(0, label(ctx, "btn_reject"), LiveIntents.receiverPi(ctx, LiveIntents.DO_REJECT, 612))
            .addAction(0, label(ctx, "btn_ai"), LiveIntents.receiverPi(ctx, LiveIntents.DO_AI_NOW, 613))
            .addAction(0, label(ctx, "btn_me"), LiveIntents.receiverPi(ctx, LiveIntents.DO_ANSWER, 614))
        if (NotifyPolicy.applyVisibility(ctx, b, NotifyEvent.AI_LIVE) != "hidden") {
            b.setFullScreenIntent(LiveIntents.previewPi(ctx, 611), true)
        }
        return b.build()
    }

    /** The phone side of the hub: [CallAudioService] and [SilentInCallService]. */
    private object ServiceHost : LiveHubHost {
        private fun ctx(): Context? = appCtx

        override fun reject(instanceId: Long): Boolean = ctx()?.let { CallAudioService.liveReject(it, instanceId) } ?: false

        override fun aiNow(): Boolean = CallAudioService.liveAnswerNow()

        override fun answer(instanceId: Long): Boolean = ctx()?.let { CallAudioService.liveAnswer(it, instanceId) } ?: false

        override fun hangup(instanceId: Long): Boolean {
            val c = ctx() ?: return false
            CallAudioService.hangupActiveCall(c, instanceId)
            return true
        }

        override fun takeOver(): Boolean {
            val c = ctx() ?: return false
            CallAudioService.requestOwnerTakeover(c)
            return true
        }

        override fun sendControl(json: String): Boolean = CallAudioService.sendLiveControl(json)

        override fun telecomHasCall(): Boolean = SilentInCallService.hasLiveCalls()

        override fun ringingInstance(): Long = SilentInCallService.ringingCallInstanceId()
    }
}

/** Intents between the notification, the preview screen and the hub (the classes live in the standalone flavor). */
object LiveIntents {
    const val PREVIEW_CLASS = "com.pixelcallai.streamer.live.CallPreviewActivity"
    const val QUICK_CARD_CLASS = "com.pixelcallai.streamer.live.CallQuickCardActivity"
    const val RECEIVER_CLASS = "com.pixelcallai.streamer.live.LiveNoteReceiver"
    const val EXTRA_DO = "live_do"
    const val KEY_NOTE = "live_note"
    const val DO_NOTE = "note"
    const val DO_REJECT = "reject"
    const val DO_HANGUP = "hangup"
    const val DO_AI_NOW = "ai_now"
    const val DO_ANSWER = "answer"
    const val DO_TAKE_OVER = "take_over"

    fun previewIntent(ctx: Context): Intent = Intent().apply {
        setClassName(ctx, PREVIEW_CLASS)
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    }

    fun previewPi(ctx: Context, code: Int): PendingIntent = PendingIntent.getActivity(
        ctx,
        code,
        previewIntent(ctx),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    fun quickCardIntent(ctx: Context): Intent = Intent().apply {
        setClassName(ctx, QUICK_CARD_CLASS)
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    }

    fun quickCardPi(ctx: Context, code: Int): PendingIntent = PendingIntent.getActivity(
        ctx,
        code,
        quickCardIntent(ctx),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** A notification button handled by the hub. [mutable] only for the reply box (Android fills the text in). */
    fun receiverPi(ctx: Context, what: String, code: Int, mutable: Boolean = false): PendingIntent {
        val i = Intent().apply {
            setClassName(ctx, RECEIVER_CLASS)
            putExtra(EXTRA_DO, what)
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
            if (mutable) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
        return PendingIntent.getBroadcast(ctx, code, i, flags)
    }

    /** A button of the notification or the preview: the hub action it stands for. */
    fun actionOf(what: String, note: String?): LiveAction? = when (what) {
        DO_REJECT -> LiveAction.Reject
        DO_HANGUP -> LiveAction.Hangup
        DO_AI_NOW -> LiveAction.AiNow
        DO_ANSWER -> LiveAction.Answer
        DO_TAKE_OVER -> LiveAction.TakeOver
        DO_NOTE -> note?.takeIf { it.isNotBlank() }?.let { LiveAction.SendNote(it) }
        else -> null
    }
}
