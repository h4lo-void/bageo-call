// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Bundle
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import com.pixelcallai.streamer.BuildConfig
import java.text.BreakIterator

/**
 * Block O: how the "AI is answering" notification shows at the top of the
 * screen. One standard route for every phone brand: Android 16 Live Updates
 * (promoted ongoing status-bar chip), or Bageo's own floating capsule when the
 * system is not known to show the chip. The same route on every brand.
 */

/** Which top-of-screen route a call notification takes. Pure, for unit tests. */
object LiveUpdateRoute {
    data class Inputs(
        val sdk: Int,
        val promoDismissed: Boolean,
        val canPostPromoted: Boolean?,
        val promotedSeen: Boolean,
        val pendingPromotion: Boolean = false,
    )

    data class Plan(
        val liveUpdate: Boolean,
        val promoted: Boolean,
    )

    const val SDK_LIVE_UPDATES = 36

    fun plan(i: Inputs): Plan {
        val liveUpdate = i.sdk >= SDK_LIVE_UPDATES && !i.promoDismissed
        // Only a state read back from the system counts as "shown" (with a short grace right
        // after requesting Android 16 promotion so the fallback capsule never flickers on top).
        val promoted = liveUpdate && i.canPostPromoted == true && (i.promotedSeen || i.pendingPromotion)
        return Plan(liveUpdate, promoted)
    }
}

/** Capsule colour by the AI's verdict. It never opens the card by itself. */
enum class CapsuleTint(val argb: Int) {
    NORMAL(0xFF000000.toInt()),
    URGENT(0xFF9A4A00.toInt()),
    SCAM(0xFFB3261E.toInt()),
    ;

    companion object {
        fun of(v: LiveVerdict?): CapsuleTint = when {
            v == null -> NORMAL
            v.kind == "scam" && v.confidence != "low" -> SCAM
            v.urgent -> URGENT
            else -> NORMAL
        }
    }
}

/** What the floating window shows now. Pure, for unit tests. */
object FloatRules {
    enum class Show { NONE, CAPSULE, CARD }

    data class Inputs(
        val phase: LivePhase?,
        val aiLiveOn: Boolean,
        val style: String,
        val canDraw: Boolean,
        val locked: Boolean,
        val bageoOnScreen: Boolean,
        val promoted: Boolean,
        val cardOpen: Boolean,
    )

    fun decide(i: Inputs): Show {
        if (i.phase != LivePhase.AI_ANSWERING) return Show.NONE
        if (!i.aiLiveOn || i.style != "float") return Show.NONE
        // Locked: the lock-screen notification takes over. Bageo open: its own screen shows the call.
        if (!i.canDraw || i.locked || i.bageoOnScreen) return Show.NONE
        if (i.cardOpen) return Show.CARD
        // The system chip is the capsule; tapping it opens the card.
        return if (i.promoted) Show.NONE else Show.CAPSULE
    }
}

/** A small floating card for the other notification events (style "float"). */
data class FloatEventCard(
    val event: NotifyEvent,
    val title: String,
    val text: String,
    val actions: List<Pair<String, PendingIntent>>,
    val open: PendingIntent?,
)

/**
 * Hook for the notify-policy block: post an event as a floating card. Returns
 * false when nothing was drawn (no permission, locked, no floating window in
 * this build), so the caller shows a banner instead.
 */
object FloatEvents {
    @Volatile
    var sink: ((Context, FloatEventCard) -> Boolean)? = null

    fun post(ctx: Context, card: FloatEventCard): Boolean = try {
        sink?.invoke(ctx, card) == true
    } catch (_: Exception) {
        false
    }

    /** Passive events go away by themselves; events that need the owner stay until handled. */
    fun autoDismissMs(e: NotifyEvent): Long? = when (e) {
        NotifyEvent.SUMMARY, NotifyEvent.ERRAND_RESULT, NotifyEvent.SCAM, NotifyEvent.REMINDER,
        NotifyEvent.AI_LIVE,
        -> 9_000L
        NotifyEvent.URGENT, NotifyEvent.AI_QUESTION, NotifyEvent.IMPORTANT_CALL -> null
    }
}

/** Cuts on user-perceived characters; never inside a combining sequence or a ZWJ emoji. */
object Graphemes {
    fun take(text: String, max: Int): String {
        if (max <= 0) return ""
        val it = BreakIterator.getCharacterInstance()
        it.setText(text)
        var end = 0
        var count = 0
        while (count < max) {
            var next = it.next()
            if (next == BreakIterator.DONE) return text
            while (next < text.length && joinsPrevious(text, next)) {
                val more = it.next()
                if (more == BreakIterator.DONE) return text
                next = more
            }
            end = next
            count++
        }
        return text.substring(0, end)
    }

    /**
     * Cuts to [columns] half-width columns: Han, kana, Hangul, fullwidth forms and emoji take
     * two, everything else one. Four Chinese characters fit in eight columns.
     */
    fun takeWidth(text: String, columns: Int): String {
        var used = 0
        var end = 0
        var n = 0
        while (used < columns) {
            val next = take(text, ++n)
            if (next.length == end) break
            val w = width(next.codePointAt(end))
            if (used + w > columns) break
            used += w
            end = next.length
        }
        return text.substring(0, end).trimEnd()
    }

    private val wideScripts = setOf(
        Character.UnicodeScript.HAN,
        Character.UnicodeScript.HIRAGANA,
        Character.UnicodeScript.KATAKANA,
        Character.UnicodeScript.HANGUL,
        Character.UnicodeScript.BOPOMOFO,
        Character.UnicodeScript.YI,
    )

    private fun width(cp: Int): Int {
        val wide = Character.UnicodeScript.of(cp) in wideScripts ||
            cp in 0x3000..0x303F || cp in 0xFF01..0xFF60 || cp in 0xFFE0..0xFFE6 || cp >= 0x1F000
        return if (wide) 2 else 1
    }

    fun count(text: String): Int {
        val it = BreakIterator.getCharacterInstance()
        it.setText(text)
        var n = 0
        var pos = it.next()
        while (pos != BreakIterator.DONE) {
            if (pos >= text.length || !joinsPrevious(text, pos)) n++
            pos = it.next()
        }
        return n
    }

    /** Older JVM break rules split some clusters; keep these glued to what comes before. */
    private fun joinsPrevious(text: String, at: Int): Boolean {
        val next = text.codePointAt(at)
        val prev = text.codePointBefore(at)
        if (prev == 0x200D || next == 0x200D) return true
        if (next in 0xFE00..0xFE0F || next in 0x1F3FB..0x1F3FF || next in 0xE0020..0xE007F) return true
        if (isRegional(next) && isRegional(prev)) {
            // Flags are pairs of regional indicators: join only the second of each pair.
            var n = 0
            var i = at
            while (i > 0 && isRegional(text.codePointBefore(i))) {
                n++
                i -= Character.charCount(text.codePointBefore(i))
            }
            return n % 2 == 1
        }
        return when (Character.getType(next).toByte()) {
            Character.NON_SPACING_MARK, Character.ENCLOSING_MARK, Character.COMBINING_SPACING_MARK -> true
            else -> false
        }
    }

    private fun isRegional(cp: Int): Boolean = cp in 0x1F1E6..0x1F1FF
}

/**
 * The "Tell the AI" reply box (RemoteInput) on the call notification, the way to
 * type from the shade and the lock screen. Same keys as the native block's
 * `LiveIntents` and `LiveNoteReceiver`: an explicit broadcast to the receiver,
 * [EXTRA_DO] = [DO_NOTE], the typed text under [KEY_NOTE].
 */
object TellAiAction {
    const val RECEIVER_CLASS = LiveIntents.RECEIVER_CLASS
    const val EXTRA_DO = LiveIntents.EXTRA_DO
    const val DO_NOTE = LiveIntents.DO_NOTE
    const val KEY_NOTE = LiveIntents.KEY_NOTE
    const val REQUEST_CODE = 7104
}

/** Short text for Android 16's Live Updates status-bar chip (<= 7 graphemes, <= 8 half-width cols). */
object LiveChipText {
    private const val MAX_GRAPHEMES = 7
    private const val MAX_COLUMNS = 8

    fun shortCriticalText(s: LiveState, aiLabel: String, scamLabel: String): String {
        val raw = when {
            s.verdict != null && s.verdict.kind == "scam" && s.verdict.confidence != "low" ->
                scamLabel.trim().ifEmpty { aiLabel.trim() }
            s.callerName.isNotBlank() -> s.callerName.trim()
            else -> aiLabel.trim()
        }.ifEmpty { "AI" }
        val byCols = Graphemes.takeWidth(raw, MAX_COLUMNS)
        val byCount = Graphemes.take(byCols, MAX_GRAPHEMES).trim()
        return byCount.ifEmpty { "AI" }
    }
}

/**
 * The real [NotificationEnhancers.enhance]: the contract's [NotificationEnhancers]
 * forwards here. Call it last, after the content intent and actions are set.
 */
object LiveUpdateEnhancers {
    private const val TAG = "LiveUpdates"
    const val ACTION_PROMO_DISMISSED = "com.pixelcallai.streamer.live.PROMO_DISMISSED"
    const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"
    const val EXTRA_SHORT_CRITICAL_TEXT = "android.shortCriticalText"
    private const val FLAG_PROMOTED_ONGOING_FALLBACK = 0x00040000
    private const val PROMO_GRACE_MS = 1_500L

    /** Notified when promoted state changes after posting so fallback overlay hides or appears. */
    @Volatile
    var onPromotedChanged: (() -> Unit)? = null

    @Volatile
    var lastPromoted: Boolean = false
        private set

    private val lock = Any()
    private val main by lazy { android.os.Handler(android.os.Looper.getMainLooper()) }
    private var receiverOn = false
    private var dismissedCall: String? = null
    private var promoRequestedCall: String? = null
    private var promoRequestedAt = 0L
    private var promotedAt = 0L
    private var promotedCache = false

    fun enhance(ctx: Context, b: NotificationCompat.Builder, s: LiveState): Enhanced {
        if (!BuildConfig.STANDALONE) return Enhanced(false)
        return try {
            enhanceInner(ctx.applicationContext ?: ctx, b, s)
        } catch (e: Exception) {
            Log.w(TAG, "enhance failed: ${e.javaClass.simpleName}")
            Enhanced(false)
        }
    }

    /**
     * Android 16 (API 36): applies platform `setRequestPromotedOngoing(true)` and
     * `setShortCriticalText(...)` on the built Notification via `recoverBuilder` (compileSdk 35),
     * keeping standard styles with no custom RemoteViews. Returns [n] unchanged on older versions.
     */
    fun promoteNotification(ctx: Context, n: Notification, s: LiveState): Notification {
        if (!BuildConfig.STANDALONE || Build.VERSION.SDK_INT < LiveUpdateRoute.SDK_LIVE_UPDATES) return n
        if (s.phase != LivePhase.AI_ANSWERING) return n
        if (synchronized(lock) { dismissedCall == s.call }) return n
        val app = ctx.applicationContext ?: ctx
        val shortText = LiveChipText.shortCriticalText(
            s,
            aiLabel = label(app, s, "who_ai").ifBlank { "AI" },
            scamLabel = res(app, "np_evt_scam").ifBlank { "Scam" },
        )
        return try {
            val nb = Notification.Builder.recoverBuilder(app, n)
            nb.javaClass.getMethod("setRequestPromotedOngoing", Boolean::class.javaPrimitiveType).invoke(nb, true)
            nb.javaClass.getMethod("setShortCriticalText", String::class.java).invoke(nb, shortText)
            val promoted = nb.build()
            val ok = try {
                promoted.javaClass.getMethod("hasPromotableCharacteristics").invoke(promoted) as? Boolean
            } catch (_: Exception) {
                null
            }
            Log.i(TAG, "live update built: short=$shortText promotable=$ok")
            promoted
        } catch (e: Exception) {
            Log.w(TAG, "promoteNotification fallback: ${e.javaClass.simpleName}")
            n
        }
    }

    /** Called right after posting an ongoing AI call notification so promotion status is read back quickly. */
    fun onLiveNoticePosted(ctx: Context) {
        if (!BuildConfig.STANDALONE || Build.VERSION.SDK_INT < LiveUpdateRoute.SDK_LIVE_UPDATES) return
        val app = ctx.applicationContext ?: ctx
        for (delayMs in longArrayOf(200L, 900L, 1_700L)) {
            main.postDelayed({ refreshPromoted(app) }, delayMs)
        }
    }

    /** Forces a fresh read-back of promotion state and notifies listeners if it changed. */
    fun refreshPromoted(ctx: Context): Boolean {
        val app = ctx.applicationContext ?: ctx
        val s = LiveCallHub.state()
        if (s == null || s.phase != LivePhase.AI_ANSWERING) {
            lastPromoted = false
            return false
        }
        val seen = promotedSeen(app, force = true)
        val pending = isPendingPromotion(s.call)
        val plan = LiveUpdateRoute.plan(
            LiveUpdateRoute.Inputs(
                sdk = Build.VERSION.SDK_INT,
                promoDismissed = synchronized(lock) { dismissedCall == s.call },
                canPostPromoted = canPostPromoted(app),
                promotedSeen = seen,
                pendingPromotion = pending,
            ),
        )
        val changed = plan.promoted != lastPromoted
        lastPromoted = plan.promoted
        if (changed) {
            Log.i(TAG, "promoted changed: promoted=${plan.promoted} seen=$seen pending=$pending")
            onPromotedChanged?.invoke()
        }
        return plan.promoted
    }

    private fun isPendingPromotion(call: String): Boolean = synchronized(lock) {
        promoRequestedCall == call && System.currentTimeMillis() - promoRequestedAt < PROMO_GRACE_MS
    }

    private fun enhanceInner(ctx: Context, b: NotificationCompat.Builder, s: LiveState): Enhanced {
        if (s.phase != LivePhase.AI_ANSWERING) {
            synchronized(lock) {
                promoRequestedCall = null
            }
            lastPromoted = false
            return Enhanced(false)
        }
        ensureReceiver(ctx)
        addTellAi(ctx, b, s)
        val canPost = canPostPromoted(ctx)
        val promoDismissed = synchronized(lock) { dismissedCall == s.call }
        if (Build.VERSION.SDK_INT >= LiveUpdateRoute.SDK_LIVE_UPDATES && !promoDismissed && canPost == true) {
            synchronized(lock) {
                if (promoRequestedCall != s.call) {
                    promoRequestedCall = s.call
                    promoRequestedAt = System.currentTimeMillis()
                }
            }
        }
        val plan = LiveUpdateRoute.plan(
            LiveUpdateRoute.Inputs(
                sdk = Build.VERSION.SDK_INT,
                promoDismissed = promoDismissed,
                canPostPromoted = canPost,
                promotedSeen = promotedSeen(ctx),
                pendingPromotion = isPendingPromotion(s.call),
            ),
        )
        if (plan.liveUpdate) {
            val shortText = LiveChipText.shortCriticalText(
                s,
                aiLabel = label(ctx, s, "who_ai").ifBlank { "AI" },
                scamLabel = res(ctx, "np_evt_scam").ifBlank { "Scam" },
            )
            b.addExtras(
                Bundle().apply {
                    putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true)
                    putString(EXTRA_SHORT_CRITICAL_TEXT, shortText)
                },
            )
            b.setOngoing(true)
            b.setColorized(false)
            b.setGroupSummary(false)
            if (s.startedAtMs > 0) {
                b.setWhen(s.startedAtMs)
                b.setShowWhen(true)
                b.setUsesChronometer(true)
            }
            b.setDeleteIntent(broadcast(ctx, ACTION_PROMO_DISMISSED, 7101, s.call))
        }
        lastPromoted = plan.promoted
        return Enhanced(plan.promoted)
    }

    /** Added once; the notification may already carry the native block's own reply box. */
    @SuppressLint("RestrictedApi")
    private fun addTellAi(ctx: Context, b: NotificationCompat.Builder, s: LiveState) {
        val present = b.mActions.any { a -> a.remoteInputs?.any { it.resultKey == TellAiAction.KEY_NOTE } == true }
        if (present) return
        val intent = Intent()
            .setClassName(ctx, TellAiAction.RECEIVER_CLASS)
            .putExtra(TellAiAction.EXTRA_DO, TellAiAction.DO_NOTE)
        // Mutable: the system writes the typed text into this intent.
        val pi = PendingIntent.getBroadcast(
            ctx,
            TellAiAction.REQUEST_CODE,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        val input = RemoteInput.Builder(TellAiAction.KEY_NOTE)
            .setLabel(label(ctx, s, "note_hint_reply"))
            .build()
        val action = NotificationCompat.Action.Builder(android.R.drawable.ic_menu_edit, label(ctx, s, "btn_tell_ai"), pi)
            .addRemoteInput(input)
            .setAllowGeneratedReplies(false)
            .setShowsUserInterface(false)
            .build()
        b.addAction(action)
    }

    /** Bageo's label in the owner's language, then the app's nine languages. */
    private fun label(ctx: Context, s: LiveState, key: String): String =
        s.labels[key]?.takeIf { it.isNotBlank() } ?: res(ctx, "lp_$key").ifEmpty { res(ctx, "ov_$key") }

    private fun broadcast(ctx: Context, action: String, code: Int, call: String): PendingIntent =
        PendingIntent.getBroadcast(
            ctx,
            code,
            Intent(action).setPackage(ctx.packageName).putExtra("call", call),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private fun ensureReceiver(ctx: Context) {
        synchronized(lock) {
            if (receiverOn) return
            receiverOn = true
        }
        val filter = IntentFilter().apply {
            addAction(ACTION_PROMO_DISMISSED)
        }
        ContextCompat.registerReceiver(
            ctx,
            object : BroadcastReceiver() {
                override fun onReceive(c: Context, intent: Intent) {
                    val call = intent.getStringExtra("call").orEmpty()
                    if (call.isEmpty() || LiveCallHub.state()?.call != call) return
                    when (intent.action) {
                        ACTION_PROMO_DISMISSED -> {
                            // Not reposted as a Live Update for the rest of this call (the guide's rule).
                            synchronized(lock) { dismissedCall = call }
                            LiveCallHub.act(c, LiveAction.DismissPromo)
                        }
                    }
                }
            },
            filter,
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    private fun canPostPromoted(ctx: Context): Boolean? {
        if (Build.VERSION.SDK_INT < LiveUpdateRoute.SDK_LIVE_UPDATES) return false
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return null
        return try {
            nm.javaClass.getMethod("canPostPromotedNotifications").invoke(nm) as? Boolean
        } catch (_: Exception) {
            null
        }
    }

    private fun promotedFlag(): Int = try {
        Notification::class.java.getField("FLAG_PROMOTED_ONGOING").getInt(null)
    } catch (_: Exception) {
        FLAG_PROMOTED_ONGOING_FALLBACK
    }

    /** Read back what the system did with our ongoing call notification. */
    private fun promotedSeen(ctx: Context, force: Boolean = false): Boolean {
        if (Build.VERSION.SDK_INT < LiveUpdateRoute.SDK_LIVE_UPDATES) return false
        val now = System.currentTimeMillis()
        synchronized(lock) {
            if (!force && now - promotedAt < 1_000) return promotedCache
        }
        val flag = promotedFlag()
        val seen = try {
            val nm = ctx.getSystemService(NotificationManager::class.java)
            nm?.activeNotifications?.any { sbn ->
                val n = sbn.notification
                n.category == Notification.CATEGORY_CALL && (n.flags and flag) != 0
            } == true
        } catch (_: Exception) {
            false
        }
        synchronized(lock) {
            promotedAt = now
            promotedCache = seen
        }
        return seen
    }

    private fun res(ctx: Context, name: String): String = try {
        val id = ctx.resources.getIdentifier(name, "string", ctx.packageName)
        if (id != 0) ctx.getString(id) else ""
    } catch (_: Exception) {
        ""
    }
}
