// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.Activity
import android.app.NotificationManager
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
            delayMs = if (lastPushMs == 0L || elapsed >= PUSH_COALESCE_MS) 0L else PUSH_COALESCE_MS - elapsed
            pushScheduled = true
        }
        if (delayMs == 0L) {
            mainHandler.post(flushRunnable)
        } else {
            mainHandler.postDelayed(flushRunnable, delayMs)
        }
    }

    private fun pushNowOnMain(st: LiveState?) {
        if (activity.isDestroyed || activity.isFinishing) return
        val wv = webViewProvider() ?: return
        val json = LiveStateJson.encode(st)
        val quoted = JSONObject.quote(json)
        wv.evaluateJavascript("if(window.__bageoLive)window.__bageoLive($quoted);", null)
    }

    @JavascriptInterface
    fun getState(): String = LiveStateJson.encode(LiveCallHub.state())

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
    fun getNotifySettings(): String = NotifySettingsCodec.encodeJson(
        settings = NotifyPolicy.settings(appCtx),
        canOverlay = canDrawOverlays(appCtx),
        canPromote = canPostPromoted(appCtx),
        canFullScreenIntent = canUseFullScreen(appCtx),
        sdkInt = Build.VERSION.SDK_INT,
    )

    @JavascriptInterface
    fun setNotifySetting(event: String, field: String, value: String): Boolean =
        NotifyPolicy.set(appCtx, event.trim(), field.trim(), value)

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
        private const val ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS = "android.settings.APP_NOTIFICATION_PROMOTION_SETTINGS"
        private const val ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT = "android.settings.MANAGE_APP_USE_FULL_SCREEN_INTENT"
        private const val EXTRA_APP_PACKAGE = "android.provider.extra.APP_PACKAGE"
    }
}

/** Pure Kotlin JSON serializer for [LiveState], testable on the JVM without Android stubs. */
internal object LiveStateJson {
    fun encode(state: LiveState?): String {
        if (state == null) return ""
        val root = linkedMapOf<String, LiveJson.Json>(
            "call" to LiveJson.Str(state.call),
            "record_id" to strOrNull(state.recordId),
            "instance_id" to LiveJson.Num(state.instanceId.toString()),
            "phase" to LiveJson.Str(state.phase.name),
            "mode" to LiveJson.Str(state.mode),
            "caller_number" to LiveJson.Str(state.callerNumber),
            "caller_name" to LiveJson.Str(state.callerName),
            "region" to strOrNull(state.region),
            "kind" to strOrNull(state.kind),
            "last" to (state.last?.let { last ->
                LiveJson.Obj(
                    linkedMapOf(
                        "at" to LiveJson.Str(last.atIso),
                        "text" to LiveJson.Str(last.text),
                        "flag" to strOrNull(last.flag),
                    ),
                )
            } ?: LiveJson.Null),
            "lines" to LiveJson.Arr(state.lines.map { line ->
                LiveJson.Obj(
                    linkedMapOf(
                        "id" to LiveJson.Str(line.id),
                        "who" to LiveJson.Str(LiveFrames.whoName(line.who)),
                        "text" to LiveJson.Str(line.text),
                        "final" to LiveJson.Bool(line.final),
                        "lang" to strOrNull(line.lang),
                        "tr" to strOrNull(line.tr),
                        "nid" to strOrNull(line.nid),
                    ),
                )
            }),
            "verdict" to (state.verdict?.let { v ->
                LiveJson.Obj(
                    linkedMapOf(
                        "kind" to LiveJson.Str(v.kind),
                        "scenario" to strOrNull(v.scenario),
                        "headline" to LiveJson.Str(v.headline),
                        "advice" to strOrNull(v.advice),
                        "confidence" to LiveJson.Str(v.confidence),
                        "urgent" to LiveJson.Bool(v.urgent),
                        "released" to LiveJson.Bool(v.released),
                    ),
                )
            } ?: LiveJson.Null),
            "ai_speaking" to LiveJson.Bool(state.aiSpeaking),
            "started_at_ms" to LiveJson.Num(state.startedAtMs.toString()),
            "ring_ends_at_ms" to LiveJson.Num(state.ringEndsAtMs.toString()),
            "owner_lang" to LiveJson.Str(state.ownerLang),
            "rtl" to LiveJson.Bool(state.rtl),
            "labels" to LiveJson.Obj(state.labels.mapValues { LiveJson.Str(it.value) }),
            "translate_active" to LiveJson.Bool(state.translateActive),
            "translate_dismissed" to LiveJson.Bool(state.translateDismissed),
            "notes" to LiveJson.Arr(state.notes.map { n ->
                LiveJson.Obj(
                    linkedMapOf(
                        "nid" to LiveJson.Str(n.nid),
                        "status" to LiveJson.Str(n.status.name),
                        "why" to strOrNull(n.why),
                    ),
                )
            }),
            "note_notice" to strOrNull(state.noteNotice),
        )
        return LiveJson.write(LiveJson.Obj(root))
    }

    private fun strOrNull(s: String?): LiveJson.Json =
        if (s != null) LiveJson.Str(s) else LiveJson.Null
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
            LiveAction.SendNote(clean)
        }
        "set_translate" -> {
            val on = extractBool(argJson) ?: return null
            LiveAction.SetTranslate(on)
        }
        else -> null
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

/** Pure Kotlin JSON serializer for [NotifySettings] returned to the web page. */
internal object NotifySettingsCodec {
    fun encodeJson(
        settings: NotifySettings,
        canOverlay: Boolean,
        canPromote: Boolean,
        canFullScreenIntent: Boolean,
        sdkInt: Int,
    ): String {
        val eventsMap = linkedMapOf<String, LiveJson.Json>()
        for (ev in NotifyEvent.entries) {
            val s = settings.events[ev] ?: continue
            eventsMap[NotifyDefaults.eventKey(ev)] = LiveJson.Obj(
                linkedMapOf(
                    "on" to LiveJson.Bool(s.on),
                    "style" to LiveJson.Str(s.style),
                    "sound" to LiveJson.Bool(s.sound),
                    "vibrate" to LiveJson.Bool(s.vibrate),
                    "lock" to LiveJson.Str(s.lock),
                ),
            )
        }
        val root = linkedMapOf<String, LiveJson.Json>(
            "events" to LiveJson.Obj(eventsMap),
            "live_translate" to LiveJson.Str(settings.liveTranslate),
            "ring_preview_on" to LiveJson.Bool(settings.ringPreviewOn),
            "ring_preview_secs" to LiveJson.Num(LiveFrames.clampRingPreviewSecs(settings.ringPreviewSecs).toString()),
            "vendor_island" to LiveJson.Str(settings.vendorIsland),
            "can_overlay" to LiveJson.Bool(canOverlay),
            "can_promote" to LiveJson.Bool(canPromote),
            "can_full_screen_intent" to LiveJson.Bool(canFullScreenIntent),
            "sdk_int" to LiveJson.Num(sdkInt.toString()),
        )
        return LiveJson.write(LiveJson.Obj(root))
    }
}
