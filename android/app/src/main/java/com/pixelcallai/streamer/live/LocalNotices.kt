// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import com.pixelcallai.streamer.BageoStatusIcon
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.MainActivity
import org.json.JSONObject
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicInteger

/**
 * Phone-side notices from the agent's `local_notice` command: summary, scam, errand result,
 * AI question, reminder. Each kind is its own [NotifyEvent], so it follows its own settings.
 */
object LocalNotices {
    private const val SLOTS = 200
    private val counter = AtomicInteger(0)
    private val alertedTags = NotifyRules.AlertedTags()

    // A retry updates only the same event for the same call. Keep raw IDs out of system tags.
    fun summaryTag(event: NotifyEvent, callId: String): String? {
        if (callId.isBlank() || event !in listOf(NotifyEvent.SUMMARY, NotifyEvent.SCAM)) return null
        val digest = MessageDigest.getInstance("SHA-256").digest(callId.toByteArray())
        return NotifyDefaults.eventKey(event) + "-" + digest.joinToString("") { "%02x".format(it) }
    }

    /**
     * Where a tap on the notice goes: the app tab, or (when no tab) the call's page. One of them at
     * most. [item]: the booking the notice is about, shown on the bookings tab.
     */
    data class OpenTarget(val tab: String, val callId: String, val item: String = "")

    fun openTarget(event: NotifyEvent, openTab: String, callId: String, taskId: String = ""): OpenTarget {
        val tab = openTab.trim().ifBlank {
            when {
                event == NotifyEvent.ERRAND_RESULT || event == NotifyEvent.AI_QUESTION -> "errands"
                callId.isBlank() -> "calls"
                else -> ""
            }
        }
        val item = taskId.trim().takeIf { tab == "bookings" && ITEM.matches(it) }.orEmpty()
        return if (tab.isNotBlank()) OpenTarget(tab, "", item) else OpenTarget("", callId.trim())
    }

    private val ITEM = Regex("[A-Za-z0-9_-]{1,64}")
    private val TAB = Regex("[a-z]{1,32}")

    /** What the page runs to go to [tab] and [item] there; null: nothing it could be. The address does when the page has no function for it. */
    fun openScript(tab: String, item: String): String? {
        if (!TAB.matches(tab)) return null
        val at = if (ITEM.matches(item)) item else ""
        val hash = if (at.isEmpty()) tab else "$tab/$at"
        return "if(window.__openMobileTab)window.__openMobileTab('$tab','$at');else location.hash='$hash';"
    }

    const val PREVIEW_MS = 10_000L
    const val PREVIEW_CARD_MS = 8_000L

    fun show(ctx: Context, notice: JSONObject, replay: Boolean = false) {
        if (!BuildConfig.STANDALONE) return
        val event = NotifyRules.eventForKind(notice.optString("kind"), notice.optBoolean("scam", false))
        post(ctx, event, notice, if (replay) Mode.REPLAY else Mode.NORMAL)
    }

    /**
     * The settings page's "try it": the event as it really comes (style, sound, vibration, lock
     * screen), also drawn over Bageo itself, gone again after [PREVIEW_MS]. False when nothing was posted.
     */
    fun showPreview(ctx: Context, event: NotifyEvent, title: String, body: String, caller: String): Boolean {
        if (!BuildConfig.STANDALONE) return false
        val notice = JSONObject()
            .put("kind", NotifyDefaults.eventKey(event))
            .put("title", title)
            .put("body", body)
            .put("caller_id", caller)
            .put("scam", event == NotifyEvent.SCAM)
        return post(ctx, event, notice, Mode.PREVIEW)
    }

    private enum class Mode { NORMAL, REPLAY, PREVIEW }

    private fun post(ctx: Context, event: NotifyEvent, notice: JSONObject, mode: Mode): Boolean {
        try {
            NotifyPolicy.applyPending(ctx)
        } catch (_: Exception) {
        }
        if (!NotifyPolicy.isDeliverable(ctx, event)) return false
        val body = notice.optString("body").trim()
        if (body.isBlank()) return false
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return false
        val chId = NotifyPolicy.channel(ctx, event)
        val callId = notice.optString("call_id").trim()
        val callerId = notice.optString("caller_id").trim()
        val title = notice.optString("title").ifBlank { callerId.ifBlank { "AI" } }
        val preview = mode == Mode.PREVIEW
        val tag = if (mode != Mode.NORMAL) "preview-" + NotifyDefaults.eventKey(event) else summaryTag(event, callId)
        val notifId = baseId(event) + if (tag == null) counter.getAndIncrement() % SLOTS else 0
        // A second "try it" alerts again: the one before goes first.
        if (preview) runCatching { nm.cancel(tag, notifId) }
        val replacing = !preview && tag != null && runCatching {
            nm.activeNotifications.any { it.tag == tag && it.id == notifId }
        }.getOrDefault(false)
        val alreadyAlerted = mode == Mode.NORMAL && alertedTags.markAndWasSeen(tag)
        val quietUpdate = replacing || alreadyAlerted
        val target = openTarget(event, notice.optString("open_tab"), callId, notice.optString("task_id"))
        val openIntent = Intent(ctx, MainActivity::class.java).apply {
            identifier = tag
            if (target.callId.isNotBlank()) putExtra("open_call_id", target.callId)
            if (target.tab.isNotBlank()) putExtra("open_tab", target.tab)
            if (target.item.isNotBlank()) putExtra("open_item", target.item)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val openPi = PendingIntent.getActivity(
            ctx,
            notifId,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val firstLine = body.lineSequence().firstOrNull().orEmpty()
        // A preview's number is made up: no "call back" that could dial it.
        val callBack: Pair<String, PendingIntent>? = if (callerId.isNotBlank() && !preview) {
            val labelId = ctx.resources.getIdentifier("sa_btn_callback", "string", ctx.packageName)
            val label = if (labelId != 0) com.pixelcallai.streamer.Prefs.localized(ctx).getString(labelId) else "Call back"
            val dialIntent = Intent().apply {
                setClassName(ctx, "com.pixelcallai.streamer.OwnerCallActivity")
                identifier = tag
                putExtra("mode", "dialer")
                putExtra("dial_number", callerId)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            }
            label to PendingIntent.getActivity(
                ctx,
                notifId + 10_000,
                dialIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        } else {
            null
        }
        // Style "float": Bageo's small floating card; the banner only when it could not be drawn.
        // Every kind keeps a quiet copy in the notification shade, and the app plays the sound and
        // vibration as set, because the card cannot and the copy must not (no second banner).
        val kv = NotifySettingsStore.kv(ctx)
        val setting = NotifySettingsStore.event(kv, event)
        val category = NotifyPolicy.eventName(ctx, kv, event)
        val card = FloatEventCard(
            event, title, firstLine, listOfNotNull(callBack), openPi,
            allowOverBageo = preview,
            autoDismissMs = if (preview) PREVIEW_CARD_MS else null,
        )
        val cardDrawn = !quietUpdate && setting.style == "float" && FloatEvents.post(ctx, card)
        val delivery = NotifyRules.localDelivery(setting.sound, setting.vibrate, cardDrawn)
        val builder = NotificationCompat.Builder(ctx, chId)
            .setSmallIcon(if (event == NotifyEvent.SCAM) BageoStatusIcon.ALERT else BageoStatusIcon.NORMAL)
            .setColor(if (event == NotifyEvent.SCAM) CapsuleTint.SCAM.argb else BageoStatusIcon.accent(ctx))
            .addExtras(BageoStatusIcon.extras())
            .setOnlyAlertOnce(tag != null)
            .setSubText(category.takeUnless { title.contains(it, ignoreCase = true) })
            .setContentTitle(title)
            .setContentText(firstLine)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(openPi)
            .setAutoCancel(true)
        callBack?.let { (label, dialPi) -> builder.addAction(android.R.drawable.ic_menu_call, label, dialPi) }
        // Style "full": the full-screen intent wakes a locked or dark screen; on a screen in use
        // Android turns it into a heads-up banner by its own rule.
        NotifyPolicy.decorate(ctx, builder, event, fullScreen = openPi)
        if (delivery.quietCopy || quietUpdate) {
            builder.setSilent(true).setOnlyAlertOnce(true).setFullScreenIntent(null, false)
        }
        when (mode) {
            Mode.REPLAY -> builder.setTimeoutAfter(60_000)
            Mode.PREVIEW -> builder.setTimeoutAfter(PREVIEW_MS)
            Mode.NORMAL -> {}
        }
        nm.notify(tag, notifId, builder.build())
        NotifyPolicy.alertLocal(ctx, delivery.appSound, delivery.appVibrate)
        return true
    }

    /** Summary keeps the id range it always had (1000..1199); the other kinds get their own so they never replace each other. */
    fun baseId(e: NotifyEvent): Int = when (e) {
        NotifyEvent.SCAM -> 1200
        NotifyEvent.ERRAND_RESULT -> 1400
        NotifyEvent.AI_QUESTION -> 1600
        NotifyEvent.REMINDER -> 1800
        else -> 1000
    }
}
