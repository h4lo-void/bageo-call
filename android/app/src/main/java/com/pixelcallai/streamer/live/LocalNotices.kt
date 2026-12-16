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

    // A retry updates only the same event for the same call. Keep raw IDs out of system tags.
    fun summaryTag(event: NotifyEvent, callId: String): String? {
        if (callId.isBlank() || event !in listOf(NotifyEvent.SUMMARY, NotifyEvent.SCAM)) return null
        val digest = MessageDigest.getInstance("SHA-256").digest(callId.toByteArray())
        return NotifyDefaults.eventKey(event) + "-" + digest.joinToString("") { "%02x".format(it) }
    }

    fun show(ctx: Context, notice: JSONObject, replay: Boolean = false) {
        if (!BuildConfig.STANDALONE) return
        val event = NotifyRules.eventForKind(notice.optString("kind"), notice.optBoolean("scam", false))
        try {
            NotifyPolicy.applyPending(ctx)
        } catch (_: Exception) {
        }
        if (!NotifyPolicy.isOn(ctx, event)) return
        val body = notice.optString("body").trim()
        if (body.isBlank()) return
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        val chId = NotifyPolicy.channel(ctx, event)
        val callId = notice.optString("call_id").trim()
        val callerId = notice.optString("caller_id").trim()
        val title = notice.optString("title").ifBlank { callerId.ifBlank { "AI" } }
        val tag = if (replay) "preview-" + NotifyDefaults.eventKey(event) else summaryTag(event, callId)
        val notifId = baseId(event) + if (tag == null) counter.getAndIncrement() % SLOTS else 0
        val replacing = tag != null && runCatching {
            nm.activeNotifications.any { it.tag == tag && it.id == notifId }
        }.getOrDefault(false)
        val openIntent = Intent(ctx, MainActivity::class.java).apply {
            identifier = tag
            if (callId.isNotBlank()) putExtra("open_call_id", callId)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val openPi = PendingIntent.getActivity(
            ctx,
            notifId,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val firstLine = body.lineSequence().firstOrNull().orEmpty()
        val callBack: Pair<String, PendingIntent>? = if (callerId.isNotBlank()) {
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
        val cardDrawn = !replacing && setting.style == "float" &&
            FloatEvents.post(ctx, FloatEventCard(event, title, firstLine, listOfNotNull(callBack), openPi))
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
        if (delivery.quietCopy || replacing) {
            builder.setSilent(true).setOnlyAlertOnce(true).setFullScreenIntent(null, false)
        }
        if (replay) builder.setTimeoutAfter(60_000)
        nm.notify(tag, notifId, builder.build())
        NotifyPolicy.alertLocal(ctx, delivery.appSound, delivery.appVibrate)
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
