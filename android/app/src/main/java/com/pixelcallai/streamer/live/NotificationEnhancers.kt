// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import com.pixelcallai.streamer.BageoStatusIcon
import com.pixelcallai.streamer.BuildConfig
import java.text.BreakIterator

/**
 * Block O: how the "AI is answering" notification shows at the top of the
 * screen. Three decorations of the same notification (Android 16 Live Updates,
 * Xiaomi focus notification, vivo atomic notification), plus Bageo's own
 * floating capsule when none of them is known to be on screen.
 *
 * Vendor keys come from the vendors' public developer documents; no vendor SDK.
 */

/** Which top-of-screen route a call notification takes. Pure, for unit tests. */
object IslandRoute {
    data class Inputs(
        val sdk: Int,
        val manufacturer: String,
        val brand: String,
        val vendorSetting: String,
        val promoDismissed: Boolean,
        val canPostPromoted: Boolean?,
        val promotedSeen: Boolean,
        val miuiProtocol: Int,
        val miuiCanShowFocus: Boolean?,
        val vivoSupported: Boolean?,
        val pendingPromotion: Boolean = false,
    )

    data class Plan(
        val liveUpdate: Boolean,
        val miui: Boolean,
        val vivo: Boolean,
        val promoted: Boolean,
        val vendor: String?,
    )

    const val SDK_LIVE_UPDATES = 36

    fun vendorOf(manufacturer: String, brand: String): String? {
        val m = manufacturer.trim().lowercase()
        val b = brand.trim().lowercase()
        return when {
            m == "xiaomi" || b == "xiaomi" || b == "redmi" || b == "poco" -> "miui"
            m == "vivo" || b == "vivo" || b == "iqoo" -> "vivo"
            else -> null
        }
    }

    fun plan(i: Inputs): Plan {
        val vendorOn = i.vendorSetting != "off"
        val vendor = vendorOf(i.manufacturer, i.brand)
        val liveUpdate = i.sdk >= SDK_LIVE_UPDATES && !i.promoDismissed
        val miui = vendorOn && vendor == "miui" && i.miuiProtocol >= 2
        // vivo answers "not supported" or "scene off" explicitly; unknown still sends (it falls back by itself).
        val vivo = vendorOn && vendor == "vivo" && i.vivoSupported != false
        // Only a state read back from the system counts as "shown" (with a short grace right
        // after requesting Android 16 promotion so the fallback capsule never flickers on top);
        // vivo cannot be read back.
        val promoted = (liveUpdate && i.canPostPromoted == true && (i.promotedSeen || i.pendingPromotion)) ||
            (miui && i.miuiCanShowFocus == true)
        val used = when {
            miui -> "miui"
            vivo -> "vivo"
            else -> null
        }
        return Plan(liveUpdate, miui, vivo, promoted, used)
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
        // The system chip or the vendor island is the capsule; tapping it opens the card.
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
 * Xiaomi HyperOS focus notification / super island (`miui.focus.param`, param_v2).
 * Developer guide pId=2131 for the top-level keys; Xiaomi's island template
 * library (linked from it) for the rest. Expanded view: template 12 for phone
 * calls, the IM component `chatInfo` plus button component 1 `actions`. Island:
 * summary template 6, `imageTextInfoLeft` (A) and `sameWidthDigitInfo` with a
 * count-up timer (B). Island text is about four Chinese characters per side
 * (Q&A pId=2146), so A gets [ISLAND_COLUMNS].
 */
object MiuiFocus {
    const val MAX_BYTES = 3072
    const val ISLAND_COLUMNS = 8
    const val KEY_PARAM = "miui.focus.param"
    const val KEY_PICS = "miui.focus.pics"
    const val KEY_ACTIONS = "miui.focus.actions"
    const val PIC_ISLAND = "miui.focus.pic_bageo_island"
    const val PIC_PROFILE = "miui.focus.pic_bageo_profile"
    const val BUSINESS = "bageo_call"

    fun actionKey(index: Int): String = "miui.focus.action_bageo_${index + 1}"

    data class Content(
        val title: String,
        val content: String,
        val aodTitle: String,
        val startMs: Long,
        val nowMs: Long,
        val actionCount: Int,
        val highlightArgb: Int?,
    )

    /** JSON for [KEY_PARAM], shortened until it fits [MAX_BYTES]. */
    fun param(c: Content): String {
        val steps = listOf(48 to 80, 24 to 40, 12 to 20, 8 to 0, 4 to 0)
        for ((t, b) in steps) {
            val json = build(c, Graphemes.take(c.title, t), Graphemes.take(c.content, b), Graphemes.take(c.aodTitle, t))
            if (json.toByteArray(Charsets.UTF_8).size <= MAX_BYTES) return json
        }
        return build(c, "", "", "")
    }

    private fun build(c: Content, title: String, content: String, aod: String): String {
        val island = Graphemes.takeWidth(title, ISLAND_COLUMNS)
        val timer = obj(
            "timerType" to num(1),
            "timerWhen" to num(c.startMs),
            "timerSystemCurrent" to num(c.nowMs),
        )
        val pic = obj("type" to num(1), "pic" to str(PIC_ISLAND))
        val big = obj(
            "imageTextInfoLeft" to obj(
                "type" to num(1),
                "picInfo" to pic,
                "textInfo" to obj("title" to str(island), "showHighlightColor" to bool(c.highlightArgb != null)),
            ),
            "sameWidthDigitInfo" to obj("timerInfo" to timer),
        )
        val islandMap = linkedMapOf<String, LiveJson.Json>(
            "islandProperty" to num(1),
            "bigIslandArea" to big,
            "smallIslandArea" to obj("picInfo" to pic),
        )
        if (c.highlightArgb != null) islandMap["highlightColor"] = str(hex(c.highlightArgb))
        val chat = linkedMapOf<String, LiveJson.Json>(
            "picProfile" to str(PIC_PROFILE),
            "title" to str(title),
        )
        if (content.isNotEmpty()) chat["content"] = str(content) else chat["timerInfo"] = timer
        val v2 = linkedMapOf<String, LiveJson.Json>(
            "protocol" to num(1),
            "business" to str(BUSINESS),
            "updatable" to bool(true),
            "islandFirstFloat" to bool(false),
            "enableFloat" to bool(false),
            "filterWhenNoPermission" to bool(false),
            "ticker" to str(title),
            "tickerPic" to str(PIC_ISLAND),
            "aodTitle" to str(aod),
            "param_island" to LiveJson.Obj(islandMap),
            "chatInfo" to LiveJson.Obj(chat),
        )
        if (c.actionCount > 0) {
            v2["actions"] = LiveJson.Arr((0 until c.actionCount.coerceAtMost(3)).map { obj("action" to str(actionKey(it))) })
        }
        return LiveJson.write(obj("param_v2" to LiveJson.Obj(v2)))
    }

    private fun hex(argb: Int): String = "#%06X".format(argb and 0xFFFFFF)
    private fun obj(vararg kv: Pair<String, LiveJson.Json>): LiveJson.Obj = LiveJson.Obj(linkedMapOf(*kv))
    private fun str(s: String) = LiveJson.Str(s)
    private fun num(n: Long) = LiveJson.Num(n.toString())
    private fun num(n: Int) = LiveJson.Num(n.toString())
    private fun bool(b: Boolean) = LiveJson.Bool(b)
}

/**
 * vivo OriginOS atomic notification (`notification.superx.*`). The official
 * scene list has no phone call; METTING (the spelling the document uses for a
 * meeting in progress) is the nearest live conversation.
 */
object VivoSuperx {
    const val SCENE = "METTING"
    const val P = "notification.superx."

    /** A resource icon or the click intent; filled in when the Bundle is built. */
    object IconRef
    object ClickRef

    data class Content(
        val first: Boolean,
        val record: Int,
        val who: String,
        val status: String,
        val speaking: Boolean,
        val bgArgb: Int,
    )

    /** Nested map: values are Int, Boolean, String, Map (a Bundle), [IconRef] or [ClickRef]. */
    fun extras(c: Content): Map<String, Any> {
        val who = Graphemes.take(c.who, 24)
        val shortWho = Graphemes.take(c.who, 6)
        val status = Graphemes.take(c.status, 40)
        return linkedMapOf(
            P + "operation" to if (c.first) 0 else 1,
            P + "showNotify" to true,
            P + "template" to 1,
            P + "scene" to SCENE,
            P + "sound" to false,
            P + "dismissWhenKill" to true,
            P + "changedRecord" to c.record,
            P + "clickResp" to ClickRef,
            P + "baseInfos" to linkedMapOf<String, Any>(
                P + "baseInfos.icon" to IconRef,
                P + "baseInfos.title" to who,
                P + "baseInfos.content" to status,
            ),
            P + "infos" to linkedMapOf<String, Any>(
                P + "infos.describe" to status,
                P + "infos.coreInfo" to who,
                P + "infos.image" to IconRef,
            ),
            P + "shortInfos" to linkedMapOf<String, Any>(
                P + "shortInfos.image" to IconRef,
                P + "shortInfos.imageClickResp" to ClickRef,
                P + "shortInfos.describeShort" to status,
                P + "shortInfos.coreInfoShort" to shortWho,
            ),
            P + "capsule" to linkedMapOf<String, Any>(
                P + "capsule.state" to 1,
                P + "capsule.icon" to IconRef,
                P + "capsule.content" to shortWho,
                P + "capsule.contentColor" to 0xFFFFFFFF.toInt(),
                P + "capsule.bgColor" to c.bgArgb,
            ),
            P + "island" to linkedMapOf<String, Any>(
                "island.superx.leftTemplate" to 1,
                "island.superx.leftInfo" to linkedMapOf<String, Any>(
                    "island.superx.leftInfo.icon" to IconRef,
                    "island.superx.leftInfo.content" to shortWho,
                ),
                "island.superx.rightTemplate" to 1,
                "island.superx.rightInfo" to linkedMapOf<String, Any>(
                    "island.superx.rightInfo.waveState" to if (c.speaking) 1 else 0,
                ),
                // 1 = go to clickResp (Bageo's card); 0 would open vivo's own card and ignore clickResp.
                "island.superx.islandClick" to 1,
                "island.superx.clickResp" to ClickRef,
            ),
        )
    }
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
object IslandEnhancers {
    private const val TAG = "LiveIsland"
    const val ACTION_OPEN_CARD = "com.pixelcallai.streamer.live.FLOAT_OPEN"
    const val ACTION_PROMO_DISMISSED = "com.pixelcallai.streamer.live.PROMO_DISMISSED"
    const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"
    const val EXTRA_SHORT_CRITICAL_TEXT = "android.shortCriticalText"
    private const val FLAG_PROMOTED_ONGOING_FALLBACK = 0x00040000
    private const val PROMO_GRACE_MS = 1_500L

    /** Set by the floating window; opens its card. Null in builds without one. */
    @Volatile
    var openCard: ((Context) -> Boolean)? = null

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
    private var vivoStarted: String? = null
    private var vivoRecord = 0
    private var promotedAt = 0L
    private var promotedCache = false
    private var miuiAt = 0L
    private var miuiCache: Boolean? = null
    private var miuiAsking = false
    private var vivoAt = 0L
    private var vivoCache: Boolean? = null

    fun enhance(ctx: Context, b: NotificationCompat.Builder, s: LiveState): Enhanced {
        if (!BuildConfig.STANDALONE) return Enhanced(false, null)
        return try {
            enhanceInner(ctx.applicationContext ?: ctx, b, s)
        } catch (e: Exception) {
            Log.w(TAG, "enhance failed: ${e.javaClass.simpleName}")
            Enhanced(false, null)
        }
    }

    /**
     * Android 16 (API 36): applies platform `setRequestPromotedOngoing(true)` and
     * `setShortCriticalText(...)` on the built Notification via `recoverBuilder` (compileSdk 35),
     * keeping standard styles with no custom RemoteViews. Returns [n] unchanged on older versions.
     */
    fun promoteNotification(ctx: Context, n: Notification, s: LiveState): Notification {
        if (!BuildConfig.STANDALONE || Build.VERSION.SDK_INT < IslandRoute.SDK_LIVE_UPDATES) return n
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
        if (!BuildConfig.STANDALONE || Build.VERSION.SDK_INT < IslandRoute.SDK_LIVE_UPDATES) return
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
        val vendor = IslandRoute.vendorOf(Build.MANUFACTURER.orEmpty(), Build.BRAND.orEmpty())
        val seen = promotedSeen(app, force = true)
        val pending = isPendingPromotion(s.call)
        val plan = IslandRoute.plan(
            IslandRoute.Inputs(
                sdk = Build.VERSION.SDK_INT,
                manufacturer = Build.MANUFACTURER.orEmpty(),
                brand = Build.BRAND.orEmpty(),
                vendorSetting = NotifyPolicy.settings(app).vendorIsland,
                promoDismissed = synchronized(lock) { dismissedCall == s.call },
                canPostPromoted = canPostPromoted(app),
                promotedSeen = seen,
                miuiProtocol = if (vendor == "miui") miuiProtocol(app) else 0,
                miuiCanShowFocus = if (vendor == "miui") miuiCanShowFocus(app) else null,
                vivoSupported = if (vendor == "vivo") vivoSupported(app) else null,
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
                vivoStarted = null
                promoRequestedCall = null
            }
            lastPromoted = false
            return Enhanced(false, null)
        }
        ensureReceiver(ctx)
        addTellAi(ctx, b, s)
        val settings = NotifyPolicy.settings(ctx)
        val vendor = IslandRoute.vendorOf(Build.MANUFACTURER.orEmpty(), Build.BRAND.orEmpty())
        val canPost = canPostPromoted(ctx)
        val promoDismissed = synchronized(lock) { dismissedCall == s.call }
        if (Build.VERSION.SDK_INT >= IslandRoute.SDK_LIVE_UPDATES && !promoDismissed && canPost == true) {
            synchronized(lock) {
                if (promoRequestedCall != s.call) {
                    promoRequestedCall = s.call
                    promoRequestedAt = System.currentTimeMillis()
                }
            }
        }
        val plan = IslandRoute.plan(
            IslandRoute.Inputs(
                sdk = Build.VERSION.SDK_INT,
                manufacturer = Build.MANUFACTURER.orEmpty(),
                brand = Build.BRAND.orEmpty(),
                vendorSetting = settings.vendorIsland,
                promoDismissed = promoDismissed,
                canPostPromoted = canPost,
                promotedSeen = promotedSeen(ctx),
                miuiProtocol = if (vendor == "miui") miuiProtocol(ctx) else 0,
                miuiCanShowFocus = if (vendor == "miui") miuiCanShowFocus(ctx) else null,
                vivoSupported = if (vendor == "vivo") vivoSupported(ctx) else null,
                pendingPromotion = isPendingPromotion(s.call),
            ),
        )
        val who = callerLabel(s)
        val status = statusLine(ctx, s)
        val tint = CapsuleTint.of(s.verdict)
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
        if (plan.miui) addMiui(ctx, b, s, who, status, tint)
        if (plan.vivo) addVivo(ctx, b, s, who, status, tint)
        lastPromoted = plan.promoted
        return Enhanced(plan.promoted, plan.vendor)
    }

    /** Fresh check for the floating window, without building a notification. */
    fun isPromotedNow(ctx: Context): Boolean {
        val vendor = IslandRoute.vendorOf(Build.MANUFACTURER.orEmpty(), Build.BRAND.orEmpty())
        if (vendor == "miui" && miuiCanShowFocus(ctx) == true && NotifyPolicy.settings(ctx).vendorIsland != "off") {
            return true
        }
        return Build.VERSION.SDK_INT >= IslandRoute.SDK_LIVE_UPDATES && canPostPromoted(ctx) == true && promotedSeen(ctx, force = true)
    }

    private fun callerLabel(s: LiveState): String =
        s.callerName.trim().ifEmpty { s.callerNumber.trim() }.ifEmpty { s.labels["ring_unknown"].orEmpty() }

    /** Verdict or AI status; never the conversation, which may show on the lock screen. */
    private fun statusLine(ctx: Context, s: LiveState): String {
        s.verdict?.headline?.takeIf { it.isNotBlank() }?.let { return it }
        val key = if (s.aiSpeaking) "ai_speaking" else "ai_listening"
        return s.labels[key] ?: res(ctx, if (s.aiSpeaking) "ov_ai_speaking" else "ov_ai_listening")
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

    @SuppressLint("RestrictedApi")
    private fun addMiui(ctx: Context, b: NotificationCompat.Builder, s: LiveState, who: String, status: String, tint: CapsuleTint) {
        val icon = iconRes(ctx)
        val actions = Bundle()
        var count = 0
        for (a in b.mActions) {
            if (count >= 2) break
            if (a.remoteInputs?.isNotEmpty() == true) continue
            val pi = a.actionIntent ?: continue
            val title = a.title?.toString().orEmpty()
            val ic = a.iconCompat?.toIcon(ctx) ?: Icon.createWithResource(ctx, icon)
            actions.putParcelable(MiuiFocus.actionKey(count), Notification.Action.Builder(ic, title, pi).build())
            count++
        }
        val param = MiuiFocus.param(
            MiuiFocus.Content(
                title = who,
                content = status,
                aodTitle = res(ctx, "ov_ai_listening").ifEmpty { status },
                startMs = s.startedAtMs,
                nowMs = System.currentTimeMillis(),
                actionCount = count,
                highlightArgb = if (tint == CapsuleTint.NORMAL) null else tint.argb,
            ),
        )
        val pics = Bundle().apply {
            putParcelable(MiuiFocus.PIC_ISLAND, Icon.createWithResource(ctx, icon))
            putParcelable(MiuiFocus.PIC_PROFILE, Icon.createWithResource(ctx, iconRes(ctx, "ov_ic_caller")))
        }
        b.addExtras(
            Bundle().apply {
                putString(MiuiFocus.KEY_PARAM, param)
                putBundle(MiuiFocus.KEY_PICS, pics)
                if (count > 0) putBundle(MiuiFocus.KEY_ACTIONS, actions)
            },
        )
        // HyperOS 2 shows nothing in the status bar without a ticker.
        b.setTicker(who)
    }

    private fun addVivo(ctx: Context, b: NotificationCompat.Builder, s: LiveState, who: String, status: String, tint: CapsuleTint) {
        val first: Boolean
        val record: Int
        synchronized(lock) {
            first = vivoStarted != s.call
            if (first) {
                vivoStarted = s.call
                vivoRecord = 0
            }
            vivoRecord++
            record = vivoRecord
        }
        val tree = VivoSuperx.extras(VivoSuperx.Content(first, record, who, status, s.aiSpeaking, tint.argb))
        val icon = Icon.createWithResource(ctx, iconRes(ctx))
        val click = broadcast(ctx, ACTION_OPEN_CARD, 7103, s.call)
        b.addExtras(toBundle(tree, icon, click))
    }

    private fun toBundle(tree: Map<String, Any>, icon: Icon, click: PendingIntent): Bundle {
        val out = Bundle()
        for ((k, v) in tree) {
            when (v) {
                is Int -> out.putInt(k, v)
                is Boolean -> out.putBoolean(k, v)
                is String -> out.putString(k, v)
                is VivoSuperx.IconRef -> out.putParcelable(k, icon)
                is VivoSuperx.ClickRef -> out.putParcelable(k, click)
                is Map<*, *> -> {
                    @Suppress("UNCHECKED_CAST")
                    out.putBundle(k, toBundle(v as Map<String, Any>, icon, click))
                }
            }
        }
        return out
    }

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
            addAction(ACTION_OPEN_CARD)
            addAction(ACTION_PROMO_DISMISSED)
        }
        ContextCompat.registerReceiver(
            ctx,
            object : BroadcastReceiver() {
                override fun onReceive(c: Context, intent: Intent) {
                    val call = intent.getStringExtra("call").orEmpty()
                    if (call.isEmpty() || LiveCallHub.state()?.call != call) return
                    when (intent.action) {
                        ACTION_OPEN_CARD -> openCard?.invoke(c.applicationContext ?: c)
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
        if (Build.VERSION.SDK_INT < IslandRoute.SDK_LIVE_UPDATES) return false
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
        if (Build.VERSION.SDK_INT < IslandRoute.SDK_LIVE_UPDATES) return false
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

    private fun miuiProtocol(ctx: Context): Int = try {
        Settings.System.getInt(ctx.contentResolver, "notification_focus_protocol", 0)
    } catch (_: Exception) {
        0
    }

    /**
     * HyperOS answers through a content provider call that may be slow, so it
     * runs off the caller's thread; until the first answer it counts as unknown
     * (the floating capsule is drawn).
     */
    private fun miuiCanShowFocus(ctx: Context): Boolean? {
        val now = System.currentTimeMillis()
        synchronized(lock) {
            if (miuiAsking || now - miuiAt < 60_000) return miuiCache
            miuiAsking = true
        }
        Thread({
            val answer = try {
                val extras = Bundle().apply { putString("package", ctx.packageName) }
                ctx.contentResolver.call(Uri.parse("content://miui.statusbar.notification.public"), "canShowFocus", null, extras)
                    ?.getBoolean("canShowFocus", false)
            } catch (_: Exception) {
                null
            }
            synchronized(lock) {
                miuiCache = answer
                miuiAt = System.currentTimeMillis()
                miuiAsking = false
            }
            Log.i(TAG, "miui canShowFocus=$answer")
        }, "bageo-miui-focus").start()
        return synchronized(lock) { miuiCache }
    }

    /** vivo's own checks, by reflection as its document shows; null when the methods are not there. */
    private fun vivoSupported(ctx: Context): Boolean? {
        val now = System.currentTimeMillis()
        synchronized(lock) {
            if (now - vivoAt < 60_000) return vivoCache
        }
        val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE)
        fun ask(name: String): Boolean? = try {
            val m = NotificationManager::class.java.getDeclaredMethod(name, String::class.java, String::class.java)
            m.isAccessible = true
            m.invoke(nm, ctx.packageName, VivoSuperx.SCENE) as? Boolean
        } catch (_: Exception) {
            null
        }
        val support = ask("isSupportCustomFun")
        val sceneOn = ask("getSceneStatus")
        val answer = when {
            support == false || sceneOn == false -> false
            support == true -> true
            else -> null
        }
        synchronized(lock) {
            vivoCache = answer
            vivoAt = now
        }
        return answer
    }

    private fun locked(ctx: Context): Boolean =
        ctx.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true

    private fun iconRes(ctx: Context, name: String = "ov_ic_island"): Int {
        val id = ctx.resources.getIdentifier(name, "drawable", ctx.packageName)
        return if (id != 0) id else BageoStatusIcon.NORMAL
    }

    private fun res(ctx: Context, name: String): String = try {
        val id = ctx.resources.getIdentifier(name, "string", ctx.packageName)
        if (id != 0) ctx.getString(id) else ""
    } catch (_: Exception) {
        ""
    }
}
