// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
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
     * most. [item]: the booking, or the errand a question notice is about. [questionId]: that question.
     */
    data class OpenTarget(val tab: String, val callId: String, val item: String = "", val questionId: String = "")

    fun openTarget(
        event: NotifyEvent,
        openTab: String,
        callId: String,
        taskId: String = "",
        questionId: String = "",
    ): OpenTarget {
        val tab = openTab.trim().ifBlank {
            when {
                event == NotifyEvent.ERRAND_RESULT || event == NotifyEvent.AI_QUESTION -> "errands"
                callId.isBlank() -> "calls"
                else -> ""
            }
        }
        val rawItem = taskId.trim()
        val qid = questionId.trim().takeIf {
            event == NotifyEvent.AI_QUESTION && ITEM.matches(rawItem) && ITEM.matches(it)
        }.orEmpty()
        val item = rawItem.takeIf {
            ITEM.matches(it) && (tab == "bookings" || (tab == "errands" && qid.isNotEmpty()))
        }.orEmpty()
        return if (tab.isNotBlank()) OpenTarget(tab, "", item, qid) else OpenTarget("", callId.trim())
    }

    private val ITEM = Regex("[A-Za-z0-9_-]{1,64}")
    private val TAB = Regex("[a-z]{1,32}")

    /** What the page runs to go to [tab] and [item] there; null: nothing it could be. The address does when the page has no function for it. */
    fun openScript(tab: String, item: String, questionId: String = ""): String? {
        if (!TAB.matches(tab)) return null
        val at = if (ITEM.matches(item)) item else ""
        val q = if (tab == "errands" && ITEM.matches(questionId)) questionId else ""
        val hash = when {
            at.isNotEmpty() && q.isNotEmpty() -> "$tab/$at/$q"
            at.isNotEmpty() -> "$tab/$at"
            else -> tab
        }
        val call = if (q.isNotEmpty()) "window.__openMobileTab('$tab','$at','$q')" else "window.__openMobileTab('$tab','$at')"
        return "if(window.__openMobileTab)$call;else location.hash='$hash';"
    }

    /** Stable tag so a later question of the same errand replaces the earlier notice. */
    fun questionTag(taskId: String): String? {
        val id = taskId.trim()
        if (!ITEM.matches(id)) return null
        val digest = MessageDigest.getInstance("SHA-256").digest(id.toByteArray())
        return "ai-question-" + digest.joinToString("") { "%02x".format(it) }
    }

    /**
     * True when the notice only repeats one that already alerted, so it updates quietly.
     * [postedQuestionId]: the question id of the notice still up under [tag]; null when none is up.
     * [alerted]: what this process already alerted for; null for a replay.
     * A question notice repeats only its own question: the next one of the same errand shares
     * the tag and still alerts, and so does one with no question id.
     */
    fun isRepeat(
        event: NotifyEvent,
        tag: String?,
        questionId: String,
        postedQuestionId: String?,
        alerted: NotifyRules.AlertedTags?,
    ): Boolean {
        if (tag == null) return false
        val perQuestion = event == NotifyEvent.AI_QUESTION && alerted != null
        val question = questionId.trim()
        if (perQuestion && question.isEmpty()) return false
        val seen = alerted?.markAndWasSeen(if (perQuestion) "$tag/$question" else tag) == true
        val stillUp = postedQuestionId != null && (!perQuestion || postedQuestionId == question)
        return seen || stillUp
    }

    private const val EXTRA_QUESTION_ID = "bageo.question_id"

    /** Tag and id of an errand question notice. The same pair replaces the previous question. */
    fun questionSlot(taskId: String): Pair<String, Int>? {
        val tag = questionTag(taskId) ?: return null
        return tag to baseId(NotifyEvent.AI_QUESTION)
    }

    /** Posted, and not a replay of an old notice. */
    fun reportsShown(posted: Boolean, replay: Boolean): Boolean = posted && !replay

    /**
     * Report only after a real post. Permission or channel off ([deliverable] false), a blank
     * body, and a replay are not reported.
     */
    fun shouldReport(deliverable: Boolean, hasBody: Boolean, replay: Boolean): Boolean =
        reportsShown(deliverable && hasBody, replay)

    private val NOTICE = Regex("[A-Za-z0-9_-]{1,64}/[A-Za-z0-9_-]{1,64}")

    /** Fields of `local_notice_shown`, or null when the id could not name one question. */
    fun shownFields(noticeId: String): Map<String, String>? {
        val id = noticeId.trim()
        if (!NOTICE.matches(id)) return null
        return mapOf("type" to "local_notice_shown", "notice_id" to id)
    }

    /** Extras a tap carries. The page reads `open_tab`, `open_item` and `open_question`. */
    fun openExtras(target: OpenTarget): Map<String, String> {
        val out = linkedMapOf<String, String>()
        if (target.callId.isNotBlank()) out["open_call_id"] = target.callId
        if (target.tab.isNotBlank()) out["open_tab"] = target.tab
        if (target.item.isNotBlank()) out["open_item"] = target.item
        if (target.questionId.isNotBlank()) out["open_question"] = target.questionId
        return out
    }

    const val PREVIEW_MS = 10_000L
    const val PREVIEW_CARD_MS = 8_000L

    /** True only when a new notice was posted and should be reported. A replay is posted, not reported. */
    fun show(ctx: Context, notice: JSONObject, replay: Boolean = false): Boolean {
        if (!BuildConfig.STANDALONE) return false
        val event = NotifyRules.eventForKind(notice.optString("kind"), notice.optBoolean("scam", false))
        return post(ctx, event, notice, if (replay) Mode.REPLAY else Mode.NORMAL)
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
        val deliverable = NotifyPolicy.isDeliverable(ctx, event)
        val body = notice.optString("body").trim()
        // Permission or channel off, or nothing to show: not posted, so not reported.
        if (!shouldReport(deliverable, body.isNotBlank(), replay = false)) return false
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return false
        val chId = NotifyPolicy.channel(ctx, event)
        val callId = notice.optString("call_id").trim()
        val callerId = notice.optString("caller_id").trim()
        val taskId = notice.optString("task_id").trim()
        val title = notice.optString("title").ifBlank { callerId.ifBlank { "AI" } }
        val preview = mode == Mode.PREVIEW
        val tag = when (mode) {
            Mode.NORMAL -> summaryTag(event, callId) ?: if (event == NotifyEvent.AI_QUESTION) questionTag(taskId) else null
            else -> "preview-" + NotifyDefaults.eventKey(event)
        }
        val notifId = baseId(event) + if (tag == null) counter.getAndIncrement() % SLOTS else 0
        // A second "try it" alerts again: the one before goes first.
        if (preview) runCatching { nm.cancel(tag, notifId) }
        val questionId = notice.optString("question_id").trim()
        val posted = if (preview || tag == null) {
            null
        } else {
            runCatching { nm.activeNotifications.firstOrNull { it.tag == tag && it.id == notifId } }.getOrNull()
        }
        val quietUpdate = !preview && isRepeat(
            event,
            tag,
            questionId,
            posted?.let { it.notification.extras?.getString(EXTRA_QUESTION_ID).orEmpty() },
            alertedTags.takeIf { mode == Mode.NORMAL },
        )
        val question = event == NotifyEvent.AI_QUESTION
        // A new question alerts like the first one did: the earlier notice goes first.
        if (question && !quietUpdate && posted != null) runCatching { nm.cancel(tag, notifId) }
        val target = openTarget(event, notice.optString("open_tab"), callId, taskId, questionId)
        val openIntent = Intent(ctx, MainActivity::class.java).apply {
            identifier = tag
            openExtras(target).forEach { (key, value) -> putExtra(key, value) }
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
            .setOnlyAlertOnce(tag != null && (!question || quietUpdate))
            .setSubText(category.takeUnless { title.contains(it, ignoreCase = true) })
            .setContentTitle(title)
            .setContentText(firstLine)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(openPi)
            .setAutoCancel(true)
        callBack?.let { (label, dialPi) -> builder.addAction(android.R.drawable.ic_menu_call, label, dialPi) }
        if (question) builder.addExtras(Bundle().apply { putString(EXTRA_QUESTION_ID, questionId) })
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
        // A replay of an old notice is shown again, and is not a new delivery.
        return reportsShown(posted = true, replay = mode == Mode.REPLAY)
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
