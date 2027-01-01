// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.Activity
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.pixelcallai.streamer.BageoStatusIcon
import com.pixelcallai.streamer.CallAudioService
import com.pixelcallai.streamer.EmergencyPause
import com.pixelcallai.streamer.OwnerCallActivity
import com.pixelcallai.streamer.OwnerRing
import org.json.JSONObject

/**
 * WebView bridge (`window.BageoLive` / `window.__bageoLive`) for standalone live preview
 * and notification settings (batch 4, block W).
 */
class LiveJsBridge(
    private val activity: Activity,
    private val webViewProvider: () -> WebView?,
) {
    private val appCtx: Context = activity.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val pushLock = Any()

    private var attached = false
    private var hostVisible = false
    private var previewVisible = false

    private var pendingState: LiveState? = null
    private var hasPending = false
    private var pushScheduled = false
    private var lastPushMs = 0L
    private var cancelPreviewRunnable: Runnable? = null

    private val hubListener: (LiveState?) -> Unit = { st ->
        schedulePush(st)
    }

    private val flushRunnable = Runnable {
        val stateToSend: LiveState?
        synchronized(pushLock) {
            pushScheduled = false
            if (!attached || !hasPending) return@Runnable
            stateToSend = pendingState
            hasPending = false
            lastPushMs = SystemClock.elapsedRealtime()
        }
        pushNowOnMain(stateToSend)
    }

    fun attach() {
        synchronized(pushLock) {
            if (attached) return
            attached = true
        }
        LiveCallHub.addListener(hubListener)
        CallAudioService.setOnLabel { id, label -> pushLabel(id, label) }
    }

    fun onHostStart() {
        hostVisible = true
        updateSurfaceShown()
        schedulePush(LiveCallHub.state())
    }

    fun onHostStop() {
        hostVisible = false
        LiveCallHub.surfaceShown(SurfaceKind.WEB, false)
    }

    fun detach() {
        synchronized(pushLock) {
            if (!attached) return
            attached = false
            hasPending = false
            pendingState = null
            pushScheduled = false
        }
        mainHandler.removeCallbacks(flushRunnable)
        LiveCallHub.removeListener(hubListener)
        CallAudioService.setOnLabel(null)
        LiveCallHub.surfaceShown(SurfaceKind.WEB, false)
    }

    private fun updateSurfaceShown() {
        val hasLive = LiveCallHub.state()?.let {
            it.phase == LivePhase.RINGING || it.phase == LivePhase.AI_ANSWERING
        } == true
        LiveCallHub.surfaceShown(SurfaceKind.WEB, hostVisible && previewVisible && hasLive)
    }

    private fun schedulePush(st: LiveState?) {
        val delayMs: Long
        synchronized(pushLock) {
            if (!attached) return
            pendingState = st
            hasPending = true
            if (pushScheduled) return
            val elapsed = SystemClock.elapsedRealtime() - lastPushMs
            val gap = if ((st?.lines?.size ?: 0) > LONG_CALL_LINES) PUSH_COALESCE_LONG_MS else PUSH_COALESCE_MS
            delayMs = if (lastPushMs == 0L || elapsed >= gap) 0L else gap - elapsed
            pushScheduled = true
        }
        if (delayMs == 0L) {
            mainHandler.post(flushRunnable)
        } else {
            mainHandler.postDelayed(flushRunnable, delayMs)
        }
    }

    private fun pushLabel(id: String, label: String) {
        if (activity.isDestroyed || activity.isFinishing) return
        val wv = webViewProvider() ?: return
        val js = "if(window.__setVerdictLabel)window.__setVerdictLabel(" +
            JSONObject.quote(id) + "," + JSONObject.quote(label) + ");"
        activity.runOnUiThread {
            if (!activity.isDestroyed && !activity.isFinishing) wv.evaluateJavascript(js, null)
        }
    }

    private fun pushNowOnMain(st: LiveState?) {
        if (activity.isDestroyed || activity.isFinishing) return
        val wv = webViewProvider() ?: return
        val json = LiveStateJson.write(st)
        val quoted = JSONObject.quote(json)
        wv.evaluateJavascript("if(window.__bageoLive)window.__bageoLive($quoted);", null)
    }

    @JavascriptInterface
    fun getState(): String = LiveStateJson.write(LiveCallHub.state())

    @JavascriptInterface
    fun act(name: String, argJson: String?): Boolean {
        val action = LiveBridgeCodec.parseAction(name, argJson) ?: return false
        if (action === LiveAction.Minimize) {
            previewVisible = false
            LiveCallHub.surfaceShown(SurfaceKind.WEB, false)
        }
        return LiveCallHub.act(appCtx, action)
    }

    @JavascriptInterface
    fun setPreviewVisible(shown: Boolean) {
        previewVisible = shown
        updateSurfaceShown()
    }

    @JavascriptInterface
    fun getNotifySettings(): String {
        val settings = NotifyPolicy.settings(appCtx)
        return NotifySettingsCodec.encodeJson(
            settings = settings,
            canOverlay = canDrawOverlays(appCtx),
            canPromote = canPostPromoted(appCtx),
            canFullScreenIntent = canUseFullScreen(appCtx),
            sdkInt = Build.VERSION.SDK_INT,
            diag = NotifyPolicy.diagnostics(appCtx, settings),
        )
    }

    @JavascriptInterface
    fun setNotifySetting(event: String, field: String, value: String): Boolean {
        val ok = NotifyPolicy.set(appCtx, event.trim(), field.trim(), value)
        // What is already on screen follows the master switch at once.
        if (ok && event.trim() == "all") {
            CallAudioService.refreshNotification(appCtx)
            EmergencyPause.showNotice(appCtx)
            LiveCallHub.refresh()
        }
        return ok
    }

    /** Android's own settings of one event's channel (its sound, pop-up, lock screen). */
    @JavascriptInterface
    fun openChannelSettings(event: String) {
        val ev = NotifySettingsStore.eventOfKey(event.trim())
        val chId = ev?.let {
            try {
                NotifyPolicy.channel(appCtx, it)
            } catch (_: Exception) {
                null
            }
        }
        val candidates = mutableListOf<Intent>()
        if (chId != null) {
            candidates += Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, appCtx.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, chId)
        }
        candidates += Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, appCtx.packageName)
        candidates += appDetailsIntent()
        launchSettingsIntent(*candidates.toTypedArray())
    }

    /**
     * The settings page's "try it" for one event: shown the way the event really comes now
     * (style, sound, vibration, lock screen), also over Bageo itself, and gone after about ten
     * seconds. Never during a call. False when the event cannot show now (switched off, or
     * notifications blocked for the app or the event).
     */
    @JavascriptInterface
    fun testNotify(event: String, sampleJson: String?): Boolean {
        val ev = NotifySettingsStore.eventOfKey(event.trim()) ?: return false
        if (CallAudioService.isAnyCallBusy() || OwnerRing.isHandedToOwner() || NotifyPolicy.isPhoneCallBusy(appCtx)) {
            return false
        }
        val enabled = try {
            NotificationManagerCompat.from(appCtx).areNotificationsEnabled()
        } catch (_: Exception) {
            true
        }
        if (!enabled || !NotifyPolicy.isOn(appCtx, ev)) return false
        val setting = NotifyPolicy.settings(appCtx).events[ev] ?: return false
        val diag = NotifyPolicy.channelDiag(appCtx, ev, setting)
        if (diag.blocked) return false
        val sample = NotifyPreviewCodec.parse(sampleJson)
        val name = NotifyPolicy.eventName(appCtx, NotifySettingsStore.kv(appCtx), ev)
        val title = sample.title.ifBlank { name }
        val caller = sample.caller.ifBlank { NotifyPreviewCodec.SAMPLE_CALLER }
        val who = sample.name.ifBlank { caller }
        val body = sample.body.ifBlank { who }
        return try {
            when (ev) {
                NotifyEvent.SUMMARY, NotifyEvent.SCAM, NotifyEvent.ERRAND_RESULT,
                NotifyEvent.AI_QUESTION, NotifyEvent.REMINDER,
                -> LocalNotices.showPreview(appCtx, ev, title, body, caller)
                NotifyEvent.IMPORTANT_CALL, NotifyEvent.URGENT, NotifyEvent.AI_LIVE ->
                    previewCall(ev, setting, diag, title, body, caller, sample.name)
            }
        } catch (_: Exception) {
            false
        }
    }

    /**
     * A call event's preview:
     * - `ai_live`: opens [CallPreviewActivity] for style `full` (when allowed), requests Android 16's
     *   promoted Live Updates status-bar chip for style `float` when promotion is allowed, or draws
     *   Bageo's floating card / heads-up banner.
     * - `important_call` / `urgent`: opens [OwnerCallActivity] (preview-only) for style `full`
     *   (when allowed), draws Bageo's floating card for `float`, or posts to the event's channel,
     *   and plays one preview sound/buzz (never the looping ringtone, never double-ringing).
     * Everything clears automatically after [LocalNotices.PREVIEW_MS].
     */
    private fun previewCall(
        ev: NotifyEvent,
        setting: EventSetting,
        diag: ChannelDiag,
        title: String,
        text: String,
        caller: String,
        callerName: String,
    ): Boolean {
        val nm = appCtx.getSystemService(NotificationManager::class.java) ?: return false
        val key = NotifyDefaults.eventKey(ev)
        val tag = "preview-$key"
        val id = PREVIEW_NOTICE_ID + ev.ordinal
        cancelPreviewRunnable?.let { mainHandler.removeCallbacks(it) }
        cancelPreviewRunnable = null
        try {
            nm.cancel(tag, id)
        } catch (_: Exception) {
        }
        val urgent = ev == NotifyEvent.URGENT
        val pre = CallPreviewRules.prepare(
            ev = ev,
            setting = setting,
            sdkInt = Build.VERSION.SDK_INT,
            canPromote = canPostPromoted(appCtx),
            canFullScreen = canUseFullScreen(appCtx),
            popLow = diag.popLow,
            screenLocked = NotifyPolicy.screenOffOrLocked(appCtx),
        )
        val startedAtMs = System.currentTimeMillis()
        val openIntent = when (pre.target) {
            PreviewTarget.LIVE_PREVIEW -> CallPreviewActivity.previewIntent(appCtx, startedAtMs)
            PreviewTarget.OWNER_CALL -> Intent(appCtx, OwnerCallActivity::class.java).apply {
                putExtra(OwnerCallActivity.EXTRA_PREVIEW_ONLY, true)
                putExtra("mode", if (urgent) OwnerCallActivity.MODE_URGENT else OwnerCallActivity.MODE_INCOMING_WL)
                putExtra("caller_id", caller)
                putExtra("caller_name", callerName)
                putExtra("reason", if (urgent) text else "")
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP,
                )
            }
        }
        val open = PendingIntent.getActivity(
            appCtx,
            id,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val live = if (ev == NotifyEvent.AI_LIVE) CallPreviewActivity.sampleLiveState(appCtx, startedAtMs) else null
        val previewText = live?.let {
            LiveText.callerTitle(appCtx, it) + " · " + LiveText.verdictLine(it.verdict)
        } ?: text
        val cardDrawn = pre.tryFloatCard && FloatEvents.post(
            appCtx,
            FloatEventCard(
                ev, title, previewText, emptyList(), open,
                allowOverBageo = true,
                autoDismissMs = LocalNotices.PREVIEW_CARD_MS,
            ),
        )
        val delivery = CallPreviewRules.delivery(ev, setting, diag.popLow, cardDrawn)
        val b = NotificationCompat.Builder(appCtx, NotifyPolicy.channel(appCtx, ev))
            .setSmallIcon(if (urgent) BageoStatusIcon.ALERT else BageoStatusIcon.NORMAL)
            .setColor(if (urgent) CapsuleTint.URGENT.argb else BageoStatusIcon.accent(appCtx))
            .addExtras(BageoStatusIcon.extras())
            .setContentTitle(title)
            .setContentText(previewText)
            .setStyle(NotificationCompat.BigTextStyle().bigText(previewText))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(if (delivery.quietCopy) NotificationCompat.PRIORITY_LOW else NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(open)
            .setAutoCancel(!pre.requestPromotedChip)
            .setTimeoutAfter(LocalNotices.PREVIEW_MS)
        NotifyPolicy.decorate(appCtx, b, ev, fullScreen = if (pre.launchFullScreen) open else null)
        if (delivery.quietCopy) b.setSilent(true).setFullScreenIntent(null, false)
        val built = if (pre.requestPromotedChip && live != null) {
            LiveUpdateEnhancers.promotePreview(appCtx, b, live)
        } else {
            b.build()
        }
        nm.notify(tag, id, built)
        val clearRunnable = Runnable {
            try {
                nm.cancel(tag, id)
            } catch (_: Exception) {
            }
        }
        cancelPreviewRunnable = clearRunnable
        mainHandler.postDelayed(clearRunnable, LocalNotices.PREVIEW_MS)
        NotifyPolicy.alertLocal(appCtx, delivery.appSound, delivery.appVibrate)
        if (pre.launchFullScreen) {
            activity.runOnUiThread {
                if (!activity.isDestroyed && !activity.isFinishing) {
                    try {
                        activity.startActivity(openIntent)
                    } catch (_: Exception) {
                    }
                }
            }
        }
        return true
    }

    @JavascriptInterface
    fun openOverlaySettings() {
        launchSettingsIntent(
            Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${appCtx.packageName}")),
            appDetailsIntent(),
        )
    }

    @JavascriptInterface
    fun openPromotionSettings() {
        launchSettingsIntent(
            Intent(ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS).putExtra(EXTRA_APP_PACKAGE, appCtx.packageName),
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, appCtx.packageName),
            appDetailsIntent(),
        )
    }

    @JavascriptInterface
    fun openFullScreenSettings() {
        launchSettingsIntent(
            Intent(ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, Uri.parse("package:${appCtx.packageName}")),
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, appCtx.packageName),
            appDetailsIntent(),
        )
    }

    private fun appDetailsIntent(): Intent =
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${appCtx.packageName}"))

    private fun launchSettingsIntent(vararg candidates: Intent) {
        activity.runOnUiThread {
            if (activity.isDestroyed || activity.isFinishing) return@runOnUiThread
            for (intent in candidates) {
                try {
                    activity.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    return@runOnUiThread
                } catch (_: ActivityNotFoundException) {
                } catch (_: Exception) {
                }
            }
        }
    }

    private fun canDrawOverlays(ctx: Context): Boolean = try {
        Settings.canDrawOverlays(ctx)
    } catch (_: Exception) {
        false
    }

    private fun canPostPromoted(ctx: Context): Boolean {
        if (Build.VERSION.SDK_INT < 36) return false
        return try {
            val nm = ctx.getSystemService(NotificationManager::class.java) ?: return false
            val m = nm.javaClass.getMethod("canPostPromotedNotifications")
            (m.invoke(nm) as? Boolean) == true
        } catch (_: Exception) {
            false
        }
    }

    private fun canUseFullScreen(ctx: Context): Boolean {
        if (Build.VERSION.SDK_INT < 34) return true
        return try {
            val nm = ctx.getSystemService(NotificationManager::class.java) ?: return true
            nm.canUseFullScreenIntent()
        } catch (_: Exception) {
            true
        }
    }

    companion object {
        private const val PUSH_COALESCE_MS = 100L
        private const val PUSH_COALESCE_LONG_MS = 500L
        private const val LONG_CALL_LINES = 200
        private const val ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS = "android.settings.APP_NOTIFICATION_PROMOTION_SETTINGS"
        private const val ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT = "android.settings.MANAGE_APP_USE_FULL_SCREEN_INTENT"
        private const val EXTRA_APP_PACKAGE = "android.provider.extra.APP_PACKAGE"
        /** Ids of the call events' previews (one per event, out of [LocalNotices]' ranges). */
        private const val PREVIEW_NOTICE_ID = 2100
    }
}

/** Pure Kotlin action & argument parser for [LiveJsBridge.act]. */
internal object LiveBridgeCodec {
    fun parseAction(name: String, argJson: String?): LiveAction? = when (name.trim()) {
        "reject" -> LiveAction.Reject
        "ai_now" -> LiveAction.AiNow
        "answer" -> LiveAction.Answer
        "hangup" -> LiveAction.Hangup
        "take_over" -> LiveAction.TakeOver
        "minimize" -> LiveAction.Minimize
        "dismiss_promo" -> LiveAction.DismissPromo
        "send_note" -> {
            val raw = extractText(argJson) ?: return null
            val clean = LiveFrames.sanitizeOwnerNote(raw) ?: return null
            LiveAction.SendNote(clean, extractCall(argJson))
        }
        "set_translate" -> {
            val on = extractBool(argJson) ?: return null
            LiveAction.SetTranslate(on)
        }
        else -> null
    }

    private fun extractCall(argJson: String?): String? {
        val parsed = LiveJson.parse(argJson?.trim().orEmpty()) as? LiveJson.Obj ?: return null
        return (parsed.map["call"] as? LiveJson.Str)?.value?.takeIf { it.isNotEmpty() }
    }

    private fun extractText(argJson: String?): String? {
        val raw = argJson?.trim().orEmpty()
        if (raw.isEmpty()) return null
        val parsed = LiveJson.parse(raw)
        return when (parsed) {
            is LiveJson.Obj -> (parsed.map["text"] as? LiveJson.Str)?.value
            is LiveJson.Str -> parsed.value
            null -> raw
            else -> null
        }
    }

    private fun extractBool(argJson: String?): Boolean? {
        val raw = argJson?.trim().orEmpty()
        if (raw.isEmpty()) return null
        val parsed = LiveJson.parse(raw)
        return when (parsed) {
            is LiveJson.Obj -> (parsed.map["on"] as? LiveJson.Bool)?.value
            is LiveJson.Bool -> parsed.value
            null -> when (raw.lowercase()) {
                "true", "1" -> true
                "false", "0" -> false
                else -> null
            }
            else -> null
        }
    }
}

/**
 * Pure Kotlin JSON serializer for [NotifySettings] returned to the web page, with what really
 * takes effect: the phone's switches ([NotifyDiagnostics]) and, per event, its channel as the
 * system keeps it and the resulting `effective_style` ([NotifyRules.effectiveStyle]).
 */
internal object NotifySettingsCodec {
    fun encodeJson(
        settings: NotifySettings,
        canOverlay: Boolean,
        canPromote: Boolean,
        canFullScreenIntent: Boolean,
        sdkInt: Int,
        diag: NotifyDiagnostics,
    ): String {
        val eventsMap = linkedMapOf<String, LiveJson.Json>()
        for (ev in NotifyEvent.entries) {
            val s = settings.events[ev] ?: continue
            val key = NotifyDefaults.eventKey(ev)
            val ch = diag.channels[ev] ?: ChannelDiag("", blocked = false, popBlocked = false, soundOff = false)
            val effective = NotifyRules.effectiveStyle(
                eventKey = key,
                s = if (settings.allOn || NotifySettingsStore.stillRings(ev)) s else s.copy(on = false),
                notifEnabled = diag.notifEnabled,
                channelBlocked = ch.blocked,
                channelPopBlocked = ch.popBlocked,
                sdkInt = sdkInt,
                canPromote = canPromote,
                canOverlay = canOverlay,
                canFullScreen = canFullScreenIntent,
                popLow = ch.popLow,
            )
            eventsMap[key] = LiveJson.Obj(
                linkedMapOf(
                    "on" to LiveJson.Bool(s.on),
                    "style" to LiveJson.Str(s.style),
                    "sound" to LiveJson.Bool(s.sound),
                    "vibrate" to LiveJson.Bool(s.vibrate),
                    "lock" to LiveJson.Str(s.lock),
                    "channel_id" to LiveJson.Str(ch.id),
                    "channel_blocked" to LiveJson.Bool(ch.blocked),
                    "channel_pop_blocked" to LiveJson.Bool(ch.popBlocked),
                    "channel_sound_off" to LiveJson.Bool(ch.soundOff),
                    "effective_style" to LiveJson.Str(effective),
                ),
            )
        }
        val root = linkedMapOf<String, LiveJson.Json>(
            "events" to LiveJson.Obj(eventsMap),
            "live_translate" to LiveJson.Str(settings.liveTranslate),
            "ring_preview_on" to LiveJson.Bool(settings.ringPreviewOn),
            "all_on" to LiveJson.Bool(settings.allOn),
            "can_overlay" to LiveJson.Bool(canOverlay),
            "can_promote" to LiveJson.Bool(canPromote),
            "can_full_screen_intent" to LiveJson.Bool(canFullScreenIntent),
            "sdk_int" to LiveJson.Num(sdkInt.toString()),
            "notif_enabled" to LiveJson.Bool(diag.notifEnabled),
            "dnd_blocking" to LiveJson.Bool(diag.dndBlocking),
            "ringer_mode" to LiveJson.Str(diag.ringerMode),
            "daily_sound" to LiveJson.Bool(diag.dailySound),
            "ai_mode" to LiveJson.Bool(diag.aiMode),
        )
        return LiveJson.write(LiveJson.Obj(root))
    }
}

/** The text a "try it" preview shows; anything missing falls back to the event's name and a made-up number. */
internal data class NotifyPreviewSample(val title: String, val body: String, val caller: String, val name: String)

internal object NotifyPreviewCodec {
    /** Clearly made up, never a real caller. */
    const val SAMPLE_CALLER = "0912-345-678"
    private const val MAX_TITLE = 80
    private const val MAX_BODY = 400
    private const val MAX_CALLER = 32

    fun parse(sampleJson: String?): NotifyPreviewSample {
        val obj = LiveJson.parse(sampleJson?.trim().orEmpty()) as? LiveJson.Obj
        fun field(name: String, max: Int): String {
            val raw = (obj?.map?.get(name) as? LiveJson.Str)?.value.orEmpty()
            val clean = raw.filter { !Character.isISOControl(it) || it == '\n' }.trim()
            return Graphemes.take(clean, max)
        }
        return NotifyPreviewSample(
            title = field("title", MAX_TITLE),
            body = field("body", MAX_BODY),
            caller = field("caller", MAX_CALLER),
            name = field("name", MAX_TITLE),
        )
    }
}

internal enum class PreviewTarget { LIVE_PREVIEW, OWNER_CALL }

internal data class CallPreviewSetup(
    val target: PreviewTarget,
    val requestPromotedChip: Boolean,
    val tryFloatCard: Boolean,
    val launchFullScreen: Boolean,
)

/** Pure rules for [LiveJsBridge.previewCall] so the preview matches real call delivery. */
internal object CallPreviewRules {
    fun prepare(
        ev: NotifyEvent,
        setting: EventSetting,
        sdkInt: Int,
        canPromote: Boolean,
        canFullScreen: Boolean,
        popLow: Boolean,
        screenLocked: Boolean = false,
    ): CallPreviewSetup {
        val target = if (ev == NotifyEvent.AI_LIVE) PreviewTarget.LIVE_PREVIEW else PreviewTarget.OWNER_CALL
        val requestPromotedChip = ev == NotifyEvent.AI_LIVE && setting.style == "float" && sdkInt >= 36 && canPromote
        val tryFloatCard = setting.style == "float" && !requestPromotedChip
        val hideOnLock = screenLocked && setting.lock == "hidden"
        val launchFullScreen = setting.style == "full" && canFullScreen && !popLow && !hideOnLock
        return CallPreviewSetup(
            target = target,
            requestPromotedChip = requestPromotedChip,
            tryFloatCard = tryFloatCard,
            launchFullScreen = launchFullScreen,
        )
    }

    fun delivery(
        ev: NotifyEvent,
        setting: EventSetting,
        popLow: Boolean,
        cardDrawn: Boolean,
    ): NotifyRules.LocalDelivery {
        // Owner-call channels have no sound or vibration of their own (OwnerRing rings on real calls),
        // so the preview always plays at most one app sound/vibration as set.
        if (NotifyRules.usesAppRing(ev)) {
            return NotifyRules.LocalDelivery(
                quietCopy = cardDrawn || popLow || setting.style == "tray",
                appSound = setting.sound,
                appVibrate = setting.vibrate,
            )
        }
        return NotifyRules.localDelivery(setting.sound, setting.vibrate, cardDrawn)
    }
}
