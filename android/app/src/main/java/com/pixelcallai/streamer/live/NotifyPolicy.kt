// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Build
import android.os.PowerManager
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.telephony.TelephonyManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.pixelcallai.streamer.BageoStatusIcon
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.Prefs

data class ChannelSpec(
    val importance: Int,
    val sound: Boolean,
    val vibrate: Boolean,
    val channelLockVisibility: Int,
)

data class ChannelResolution(
    val id: String,
    val create: Boolean,
    val deferred: Boolean,
    val deleteIds: List<String>,
    val spec: ChannelSpec,
)

/** What the system reports for an existing channel. */
data class ChannelActual(val importance: Int, val hasSound: Boolean, val vibrates: Boolean, val lockVisibility: Int)

/** The rules, with no Android classes, so the unit tests can run them on the JVM. */
object NotifyRules {
    const val IMPORTANCE_LOW = 2
    const val IMPORTANCE_DEFAULT = 3
    const val IMPORTANCE_HIGH = 4

    private const val VISIBILITY_NO_OVERRIDE = -1000
    private const val VISIBILITY_PUBLIC = 1
    private const val VISIBILITY_PRIVATE = 0
    private const val VISIBILITY_SECRET = -1

    /** Channels the app made before this block. Deleted once; one the service still holds waits for a later start. */
    val LEGACY_CHANNEL_IDS = listOf("bageo_live_call", "bageo_owner_calls", "bageo_call_summaries")

    /** Android plays a channel's sound and vibration only from importance DEFAULT up, so a tray channel that only vibrates needs it too. */
    fun importanceFor(style: String, sound: Boolean, vibrate: Boolean = false): Int = when (style) {
        "full", "float", "banner" -> IMPORTANCE_HIGH
        else -> if (sound || vibrate) IMPORTANCE_DEFAULT else IMPORTANCE_LOW
    }

    /** What the app itself does for a phone-side notice; see [localDelivery]. */
    data class LocalDelivery(val quietCopy: Boolean, val appSound: Boolean, val appVibrate: Boolean)

    /**
     * Style `float` draws Bageo's own card, which cannot ring or buzz, and the notification kept in
     * the shade for it is quiet (no second banner). So when the card was drawn the app plays the
     * sound and the vibration as set. Any other case, or a card that could not be drawn, leaves
     * everything to the notification and its channel.
     */
    fun localDelivery(sound: Boolean, vibrate: Boolean, cardDrawn: Boolean): LocalDelivery =
        if (cardDrawn) LocalDelivery(quietCopy = true, appSound = sound, appVibrate = vibrate)
        else LocalDelivery(quietCopy = false, appSound = false, appVibrate = false)

    data class AppAlertPlan(val sound: Boolean, val vibrate: Boolean)

    /**
     * What the app may play itself: nothing while Do Not Disturb filters (any filter above "all"),
     * no sound unless the ringer is normal, no vibration when the ringer is silent.
     */
    fun appAlertPlan(sound: Boolean, vibrate: Boolean, ringerMode: Int, interruptionFilter: Int): AppAlertPlan {
        if (interruptionFilter > INTERRUPTION_FILTER_ALL) return AppAlertPlan(sound = false, vibrate = false)
        return AppAlertPlan(
            sound = sound && ringerMode == RINGER_NORMAL,
            vibrate = vibrate && ringerMode != RINGER_SILENT,
        )
    }

    /** A full-screen intent only for style `full`, with the permission and a channel that still pops up. */
    fun keepFullScreen(style: String, canFullScreen: Boolean, channelPopLow: Boolean = false): Boolean =
        style == "full" && canFullScreen && !channelPopLow

    const val CALL_STATE_IDLE = 0
    const val AUDIO_MODE_RINGTONE = 1
    const val AUDIO_MODE_IN_CALL = 2
    const val AUDIO_MODE_IN_COMMUNICATION = 3
    const val AUDIO_MODE_CALL_SCREENING = 4

    /**
     * True when the system reports any ringing, dialling, or active cellular/VoIP call — including
     * normal-phone-mode calls where `CallAudioService` returned before setting `anyCallBusy`.
     */
    fun isSystemCallBusy(
        audioMode: Int,
        telephonyCallState: Int,
        telecomInCall: Boolean,
    ): Boolean =
        telecomInCall ||
            telephonyCallState != CALL_STATE_IDLE ||
            audioMode == AUDIO_MODE_RINGTONE ||
            audioMode == AUDIO_MODE_IN_CALL ||
            audioMode == AUDIO_MODE_IN_COMMUNICATION ||
            audioMode == AUDIO_MODE_CALL_SCREENING

    const val INTERRUPTION_FILTER_ALL = 1
    const val RINGER_SILENT = 0
    const val RINGER_NORMAL = 2

    fun channelHash(style: String, sound: Boolean, vibrate: Boolean, lock: String): String {
        val text = "$style|${if (sound) "on" else "off"}|${if (vibrate) "on" else "off"}|$lock"
        var h = 2166136261L
        for (b in text.toByteArray(Charsets.UTF_8)) {
            h = ((h xor (b.toLong() and 0xFF)) * 16777619L) and 0xFFFFFFFFL
        }
        return (h and 0xFFFFFFL).toString(16).padStart(6, '0')
    }

    fun signature(s: EventSetting): String = channelHash(s.style, s.sound, s.vibrate, s.lock)

    fun channelId(e: NotifyEvent, hash: String, n: Int): String = "bageo_${NotifyDefaults.eventKey(e)}_${hash}_v$n"

    /** `system` leaves the verdict to the notification itself (private plus a public version). */
    fun channelLockVisibility(lock: String): Int = when (lock) {
        "full" -> VISIBILITY_PUBLIC
        "hidden" -> VISIBILITY_SECRET
        else -> VISIBILITY_NO_OVERRIDE
    }

    fun notificationVisibility(lock: String): Int = when (lock) {
        "full" -> VISIBILITY_PUBLIC
        "hidden" -> VISIBILITY_SECRET
        else -> VISIBILITY_PRIVATE
    }

    /**
     * `important_call` and `urgent` ring and vibrate through [com.pixelcallai.streamer.OwnerRing]
     * (looping phone ringtone or in-ear call-waiting tone), so their notification channels stay
     * silent (like [com.pixelcallai.streamer.OwnerRing]'s incoming channel) and never double-alert.
     */
    fun usesAppRing(e: NotifyEvent?): Boolean =
        e == NotifyEvent.IMPORTANT_CALL || e == NotifyEvent.URGENT

    fun specFor(s: EventSetting, event: NotifyEvent? = null): ChannelSpec {
        val appRings = usesAppRing(event)
        val sound = if (appRings) false else s.sound
        val vibrate = if (appRings) false else s.vibrate
        return ChannelSpec(importanceFor(s.style, sound, vibrate), sound, vibrate, channelLockVisibility(s.lock))
    }

    /** True when the system's channel no longer matches what Bageo asked for (the user changed it). */
    fun drifted(spec: ChannelSpec, actual: ChannelActual): Boolean =
        actual.importance != spec.importance ||
            actual.hasSound != spec.sound ||
            actual.vibrates != spec.vibrate ||
            actual.lockVisibility != spec.channelLockVisibility

    fun eventForKind(kind: String?, scamFlag: Boolean = false): NotifyEvent = when (kind?.trim()?.lowercase()) {
        "scam", "scam_summary" -> NotifyEvent.SCAM
        "errand_result" -> NotifyEvent.ERRAND_RESULT
        "ai_question" -> NotifyEvent.AI_QUESTION
        "reminder" -> NotifyEvent.REMINDER
        "summary", "call_summary" -> NotifyEvent.SUMMARY
        else -> if (scamFlag) NotifyEvent.SCAM else NotifyEvent.SUMMARY
    }

    fun legacyChannelId(e: NotifyEvent): String = when (e) {
        NotifyEvent.AI_LIVE -> "bageo_live_call"
        NotifyEvent.IMPORTANT_CALL, NotifyEvent.URGENT -> "bageo_owner_calls"
        else -> "bageo_call_summaries"
    }

    /**
     * Decides which channel an event uses now. Persisting the new id here is the commit point:
     * when `create` is true the caller creates that channel and deletes `deleteIds`.
     * While the event is `ai_live` and its channel carries a live notification (the foreground
     * service), nothing is rebuilt; the change waits and applies on the next call here after the call.
     */
    fun resolve(
        kv: NotifyKv,
        e: NotifyEvent,
        setting: EventSetting,
        activeInChannel: Boolean,
        channelExists: Boolean,
        force: Boolean = false,
    ): ChannelResolution {
        val k = NotifyDefaults.eventKey(e)
        val spec = specFor(setting, e)
        val sig = signature(setting)
        val curId = kv.get("n.$k.ch_id")
        val curSig = kv.get("n.$k.ch_sig")
        if (curId != null && curSig == sig && channelExists && !force) {
            return ChannelResolution(curId, create = false, deferred = false, deleteIds = emptyList(), spec = spec)
        }
        if (curId != null && e == NotifyEvent.AI_LIVE && activeInChannel && channelExists) {
            return ChannelResolution(curId, create = false, deferred = true, deleteIds = emptyList(), spec = spec)
        }
        val n = (kv.get("n.$k.ch_n")?.toIntOrNull() ?: 0) + 1
        val id = channelId(e, sig, n)
        kv.put("n.$k.ch_n", n.toString())
        kv.put("n.$k.ch_sig", sig)
        kv.put("n.$k.ch_id", id)
        return ChannelResolution(id, create = true, deferred = false, deleteIds = listOfNotNull(curId), spec = spec)
    }

    /**
     * A channel may only be deleted when the active notifications are known and none uses it:
     * deleting a channel a foreground service notification sits in removes that notification
     * (and the system does not throw). `null` means the list could not be read: delete nothing.
     */
    fun canDelete(id: String, activeChannelIds: Set<String>?): Boolean =
        activeChannelIds != null && id !in activeChannelIds

    /** The `ai_live` channel counts as in use when the active list cannot be read. */
    fun aiLiveInUse(curId: String?, activeChannelIds: Set<String>?): Boolean =
        curId != null && (activeChannelIds == null || curId in activeChannelIds)

    /** Splits the old channels into those to delete now and those to keep for a later try. */
    fun legacyPurgePlan(kv: NotifyKv, activeChannelIds: Set<String>?): Pair<List<String>, List<String>> =
        legacyLeft(kv).partition { canDelete(it, activeChannelIds) }

    fun legacyLeft(kv: NotifyKv): List<String> =
        kv.get("n.legacy_left")?.split(',')?.filter { it.isNotBlank() } ?: LEGACY_CHANNEL_IDS

    fun setLegacyLeft(kv: NotifyKv, left: List<String>) = kv.put("n.legacy_left", left.joinToString(","))

    /**
     * Events whose channel is made only when a notice of theirs is to be posted. Errands do not ask
     * the owner anything during the call now, so the channel would sit in the system's list unused.
     */
    fun madeOnDemand(e: NotifyEvent): Boolean = e == NotifyEvent.AI_QUESTION

    /** The events whose channels are made ready at start. */
    fun readyAtStart(): List<NotifyEvent> = NotifyEvent.entries.filterNot { madeOnDemand(it) }

    /**
     * Takes away, once, the [madeOnDemand] channels an older version made at start. One with a notice
     * still up, or that [delete] could not remove, stays as it is and waits for a later try. A channel
     * made for a real notice after that is kept like any other.
     */
    fun retireOnDemand(kv: NotifyKv, activeChannelIds: Set<String>?, delete: (String) -> Boolean) {
        for (e in NotifyEvent.entries.filter { madeOnDemand(it) }) {
            val k = NotifyDefaults.eventKey(e)
            if (kv.get("n.$k.ch_retired") != null) continue
            val id = kv.get("n.$k.ch_id")
            if (id != null) {
                if (!canDelete(id, activeChannelIds) || !delete(id)) continue
                // `ch_n` stays: the system would bring a deleted channel's old state back under the same id.
                for (field in listOf("ch_id", "ch_sig", "drift_ok", "heal")) kv.remove("n.$k.$field")
            }
            kv.put("n.$k.ch_retired", "1")
        }
    }

    /**
     * Whether the AI's call notice may alert now. Only the first post of a call alerts, once;
     * later updates (lines, verdict, buttons) stay quiet. Sound and vibration come from the
     * channel (built from the same settings), so `alert` only means "do not silence this post".
     * A call screen already on show, or the owner's own call, gets no alert.
     */
    fun liveAlert(
        setting: EventSetting,
        firstPublish: Boolean,
        screenShowing: Boolean,
        ownerOnCall: Boolean,
        canFullScreen: Boolean,
        screenLocked: Boolean = false,
        inCall: Boolean = false,
        dailySound: Boolean = false,
        notifEnabled: Boolean = true,
        channelBlocked: Boolean = false,
        channelPopLow: Boolean = false,
        channelSoundOff: Boolean = false,
    ): LiveAlert {
        if (!setting.on || !notifEnabled || channelBlocked || !firstPublish || screenShowing || ownerOnCall) {
            return LiveAlert.NONE
        }
        val effectiveSound = setting.sound && !channelSoundOff
        val pops = setting.style == "float" || ((setting.style == "full" || setting.style == "banner") && !channelPopLow)
        if (!pops && !effectiveSound && !setting.vibrate) return LiveAlert.NONE
        val full = setting.style == "full"
        // Style full opens the live call screen itself, locked or not (unless the lock screen
        // must hide the call or the system turned off pop-ups on the channel).
        val openScreen = full && canFullScreen && !channelPopLow && !(screenLocked && setting.lock == "hidden")
        // The call notice is ongoing (a call-style foreground notice), and the system chip is all it
        // shows on a screen in use. So with the screen on, a short-lived second notice carries the
        // alert (banner, or full without the permission: a heads-up banner), or Bageo's floating
        // card does (float).
        val headsUp = when {
            screenLocked -> HeadsUp.NONE
            full -> if (openScreen || channelPopLow) HeadsUp.NONE else HeadsUp.BANNER
            setting.style == "banner" -> if (channelPopLow) HeadsUp.NONE else HeadsUp.BANNER
            setting.style == "float" -> HeadsUp.CARD
            else -> HeadsUp.NONE
        }
        // In a call Android plays only a short in-call beep for the notice, and the floating card
        // cannot ring: the app plays the notice sound once itself (when the phone is not silenced).
        val appSound = effectiveSound && dailySound && (inCall || headsUp == HeadsUp.CARD)
        return LiveAlert(
            alert = true,
            fullScreen = full && canFullScreen && !channelPopLow && screenLocked && setting.lock != "hidden",
            // While a call is up Android drops the notice's vibration (it plays only a short in-call
            // beep) and the full-screen intent has not been seen to launch, so the app does both itself.
            launchScreen = openScreen,
            vibrateInCall = setting.vibrate && inCall,
            headsUp = headsUp,
            appSound = appSound,
            appVibrate = appSound && !inCall && setting.vibrate,
        )
    }

    /** The AI's call notice when "AI on call" is off: the plain silent service notice, no caller, no call style. */
    fun hideAiLiveNotice(inAiCall: Boolean, aiLiveOn: Boolean): Boolean = inAiCall && !aiLiveOn

    /**
     * What the owner's ring ([NotifyEvent.IMPORTANT_CALL] for a call that rings the owner directly,
     * [NotifyEvent.URGENT] for the urgent prompt during an AI call) does under its settings.
     */
    data class OwnerAlertPlan(
        /** Urgent prompt switched off: the AI keeps the call and takes a message. */
        val declineUrgent: Boolean = false,
        val ring: Boolean = false,
        val vibrate: Boolean = false,
        /** Post the owner-call notice at all. */
        val notice: Boolean = true,
        /** Post it quiet (shade only, no banner, no full-screen screen). */
        val quietNotice: Boolean = false,
        /** The notice may carry a full-screen intent. */
        val fullScreen: Boolean = false,
        /** Open the call screen right away. */
        val launchScreen: Boolean = false,
        /** Try Bageo's floating card first (the notice goes quiet when it is drawn). */
        val floatCard: Boolean = false,
    )

    fun ownerAlert(
        urgent: Boolean,
        s: EventSetting,
        screenLocked: Boolean,
        notifEnabled: Boolean = true,
        channelBlocked: Boolean = false,
        channelPopLow: Boolean = false,
        canFullScreen: Boolean = true,
    ): OwnerAlertPlan {
        if (!s.on || !notifEnabled || channelBlocked) {
            // A call that rings the owner must still be answerable when notifications are allowed: a quiet notice stays.
            return if (urgent) {
                OwnerAlertPlan(declineUrgent = true, notice = false)
            } else {
                OwnerAlertPlan(notice = notifEnabled, quietNotice = true)
            }
        }
        val hideOnLock = screenLocked && s.lock == "hidden"
        return when (s.style) {
            "full" -> {
                val fullOk = canFullScreen && !hideOnLock && !channelPopLow
                OwnerAlertPlan(
                    ring = s.sound,
                    vibrate = s.vibrate,
                    quietNotice = channelPopLow,
                    fullScreen = fullOk,
                    launchScreen = fullOk,
                )
            }
            "float" -> OwnerAlertPlan(ring = s.sound, vibrate = s.vibrate, quietNotice = channelPopLow, floatCard = true)
            else -> OwnerAlertPlan(ring = s.sound, vibrate = s.vibrate, quietNotice = channelPopLow)
        }
    }

    /** The standby notice: [persistent] shows Bageo's icon in the status bar, otherwise it is folded away. */
    data class IdleNotice(
        val channelId: String,
        val lowChannel: Boolean,
        val minPriority: Boolean,
        val deferred: Boolean,
        val switchButton: Boolean,
    )

    const val IDLE_CHANNEL_ID = "bageo_service_idle"
    const val SILENT_SERVICE_CHANNEL_ID = "call_stream_silent"

    fun idleNotice(persistent: Boolean, aiMode: Boolean): IdleNotice =
        if (persistent) {
            IdleNotice(IDLE_CHANNEL_ID, lowChannel = true, minPriority = false, deferred = false, switchButton = aiMode)
        } else {
            IdleNotice(SILENT_SERVICE_CHANNEL_ID, lowChannel = false, minPriority = true, deferred = true, switchButton = false)
        }

    /** A scam verdict during the AI's call alerts once per call (the summary after the call replaces it quietly). */
    fun scamAlertInCall(
        kind: String,
        released: Boolean,
        callActive: Boolean,
        ownerHandling: Boolean,
        callId: String,
        alertedCallId: String?,
        scamOn: Boolean,
    ): Boolean =
        scamOn && callActive && !ownerHandling && !released && callId.isNotBlank() &&
            kind.trim().lowercase() == "scam" && alertedCallId != callId

    /**
     * A write from the settings page rebuilds the event's channel when the system's copy no longer
     * matches (the user changed or blocked it in Android's settings): the app setting wins again.
     */
    fun healOnSet(spec: ChannelSpec, actual: ChannelActual, on: Boolean): Boolean =
        drifted(spec, actual) || (on && actual.importance == IMPORTANCE_NONE)

    const val IMPORTANCE_NONE = 0

    fun ringerModeName(mode: Int): String = when (mode) {
        RINGER_SILENT -> "silent"
        RINGER_VIBRATE -> "vibrate"
        else -> "normal"
    }

    const val RINGER_VIBRATE = 1

    /**
     * Remembers non-preview tags that already alerted in this process (bounded FIFO), so a
     * post-call scam summary arriving after the owner swiped away the in-call scam alert still
     * posts quietly instead of ringing or drawing a second card for the same call.
     */
    class AlertedTags(private val limit: Int = 64) {
        private val seen = LinkedHashSet<String>()

        @Synchronized
        fun markAndWasSeen(tag: String?): Boolean {
            if (tag.isNullOrBlank()) return false
            if (!seen.add(tag)) return true
            while (seen.size > limit) {
                val it = seen.iterator()
                if (it.hasNext()) {
                    it.next()
                    it.remove()
                }
            }
            return false
        }
    }

    /** What the system's copy of an event's channel does to the setting (see [effectiveStyle]). */
    fun channelDiag(
        id: String,
        importance: Int?,
        hasSound: Boolean,
        groupBlocked: Boolean,
        s: EventSetting,
        event: NotifyEvent? = null,
    ): ChannelDiag {
        val blocked = importance == IMPORTANCE_NONE || groupBlocked
        val popLow = importance != null && importance in 1 until IMPORTANCE_HIGH
        return ChannelDiag(
            id = id,
            blocked = blocked,
            popBlocked = (s.style == "full" || s.style == "banner") && popLow,
            soundOff = s.sound && !usesAppRing(event) && s.style != "float" && importance != null && !hasSound,
            popLow = popLow,
        )
    }

    /**
     * What the owner actually gets for an event now: `off`, `live_chip` (Android 16 promoted call
     * chip), `full`, `float`, `banner` or `tray`. [popLow]: the channel no longer pops up (a banner
     * that falls back from a card or a full screen lands in the shade).
     */
    fun effectiveStyle(
        eventKey: String,
        s: EventSetting,
        notifEnabled: Boolean,
        channelBlocked: Boolean,
        channelPopBlocked: Boolean,
        sdkInt: Int,
        canPromote: Boolean,
        canOverlay: Boolean,
        canFullScreen: Boolean,
        popLow: Boolean = channelPopBlocked,
    ): String = when {
        !s.on || !notifEnabled || channelBlocked -> "off"
        eventKey == "ai_live" && sdkInt >= 36 && canPromote && s.style == "float" -> "live_chip"
        s.style == "float" && !canOverlay -> if (channelPopBlocked || popLow) "tray" else "banner"
        s.style == "full" && !canFullScreen -> if (channelPopBlocked || popLow) "tray" else "banner"
        (s.style == "full" || s.style == "banner") && channelPopBlocked -> "tray"
        else -> s.style
    }
}

/** The system's copy of one event's channel, for the settings page. */
data class ChannelDiag(
    val id: String,
    val blocked: Boolean,
    val popBlocked: Boolean,
    val soundOff: Boolean,
    val popLow: Boolean = popBlocked,
)

/** Phone-wide facts that decide whether the notify settings can take effect. */
data class NotifyDiagnostics(
    val notifEnabled: Boolean,
    val dndBlocking: Boolean,
    val ringerMode: String,
    val dailySound: Boolean,
    val aiMode: Boolean,
    val channels: Map<NotifyEvent, ChannelDiag>,
)

enum class HeadsUp { NONE, BANNER, CARD }

/**
 * [alert]: the post is not silenced. [fullScreen]: carry a full-screen intent.
 * [launchScreen]: also open the live call screen directly (style full, with the permission).
 * [vibrateInCall]: the app vibrates once itself, because the system does not during a call.
 * [headsUp]: the visible alert for a screen in use. With [HeadsUp.BANNER] the extra notice carries
 * the sound, so the ongoing one stays quiet ([quietOngoing]) and nothing rings twice.
 * [appSound] / [appVibrate]: the app plays the notice sound (and, out of a call, the vibration)
 * once itself; the ongoing notice then stays quiet too.
 */
data class LiveAlert(
    val alert: Boolean,
    val fullScreen: Boolean,
    val launchScreen: Boolean = false,
    val vibrateInCall: Boolean = false,
    val headsUp: HeadsUp = HeadsUp.NONE,
    val appSound: Boolean = false,
    val appVibrate: Boolean = false,
) {
    val quietOngoing: Boolean get() = headsUp == HeadsUp.BANNER || appSound

    companion object {
        val NONE = LiveAlert(alert = false, fullScreen = false)
    }
}

object NotifyPolicy {
    private val lock = Any()
    private var reconciled = false

    fun channel(ctx: Context, e: NotifyEvent): String {
        if (!BuildConfig.STANDALONE) return legacyEventChannel(ctx, e)
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return NotifyRules.legacyChannelId(e)
        synchronized(lock) {
            val kv = NotifySettingsStore.kv(ctx)
            ensureReady(ctx, kv, nm)
            return ensureChannel(ctx, kv, nm, e)
        }
    }

    fun settings(ctx: Context): NotifySettings {
        if (!BuildConfig.STANDALONE) return NotifyDefaults.settings()
        return NotifySettingsStore.load(migratedKv(ctx))
    }

    /** "All phone notifications"; every Bageo notice outside the events checks it. */
    fun allOn(ctx: Context): Boolean {
        if (!BuildConfig.STANDALONE) return true
        return NotifySettingsStore.allOn(NotifySettingsStore.kv(ctx))
    }

    fun isOn(ctx: Context, e: NotifyEvent): Boolean {
        if (!BuildConfig.STANDALONE) return true
        return NotifySettingsStore.effective(migratedKv(ctx), e).on
    }

    /** True when the event is switched on in Bageo and neither app notifications nor its system channel are blocked. */
    fun isDeliverable(ctx: Context, e: NotifyEvent): Boolean {
        if (!BuildConfig.STANDALONE) return true
        if (!areAppNotificationsEnabled(ctx)) return false
        val s = NotifySettingsStore.effective(migratedKv(ctx), e)
        if (!s.on) return false
        return !channelDiag(ctx, e, s).blocked
    }

    private fun areAppNotificationsEnabled(ctx: Context): Boolean = try {
        NotificationManagerCompat.from(ctx).areNotificationsEnabled()
    } catch (_: Exception) {
        true
    }

    /** What the first post of an AI call's notice does (see [NotifyRules.liveAlert]). */
    fun liveAlert(ctx: Context, firstPublish: Boolean, screenShowing: Boolean, ownerOnCall: Boolean): LiveAlert {
        if (!BuildConfig.STANDALONE) return LiveAlert.NONE
        val s = NotifySettingsStore.effective(migratedKv(ctx), NotifyEvent.AI_LIVE)
        val notifEnabled = areAppNotificationsEnabled(ctx)
        val diag = channelDiag(ctx, NotifyEvent.AI_LIVE, s)
        val canFull = canUseFullScreen(ctx)
        val dailySound = try {
            Prefs.isStandaloneDailySound(ctx)
        } catch (_: Exception) {
            false
        }
        val plan = NotifyRules.liveAlert(
            s, firstPublish, screenShowing, ownerOnCall, canFull,
            screenLocked = screenOffOrLocked(ctx),
            inCall = phoneInCall(ctx),
            dailySound = dailySound,
            notifEnabled = notifEnabled,
            channelBlocked = diag.blocked,
            channelPopLow = diag.popLow,
            channelSoundOff = diag.soundOff,
        )
        if (firstPublish) {
            Log.i(
                "NotifyPolicy",
                "ai_live first post: style=${s.style} enabled=$notifEnabled chBlocked=${diag.blocked} " +
                    "popLow=${diag.popLow} soundOff=${diag.soundOff} canFullScreen=$canFull alert=${plan.alert} " +
                    "fsi=${plan.fullScreen} launch=${plan.launchScreen} appVibrate=${plan.vibrateInCall} " +
                    "appSound=${plan.appSound} heads=${plan.headsUp} showing=$screenShowing owner=$ownerOnCall",
            )
        }
        return plan
    }

    /** What the owner's ring does under the important-call or urgent settings ([NotifyRules.ownerAlert]). */
    fun ownerAlert(ctx: Context, urgent: Boolean): NotifyRules.OwnerAlertPlan {
        val e = if (urgent) NotifyEvent.URGENT else NotifyEvent.IMPORTANT_CALL
        if (!BuildConfig.STANDALONE) return NotifyRules.ownerAlert(urgent, NotifyDefaults.settings().events.getValue(e), false)
        val s = NotifySettingsStore.effective(migratedKv(ctx), e)
        val notifEnabled = try {
            NotificationManagerCompat.from(ctx).areNotificationsEnabled()
        } catch (_: Exception) {
            true
        }
        val diag = channelDiag(ctx, e, s)
        val canFull = canUseFullScreen(ctx)
        val plan = NotifyRules.ownerAlert(
            urgent = urgent,
            s = s,
            screenLocked = screenOffOrLocked(ctx),
            notifEnabled = notifEnabled,
            channelBlocked = diag.blocked,
            channelPopLow = diag.popLow,
            canFullScreen = canFull,
        )
        Log.i(
            "NotifyPolicy",
            "${NotifyDefaults.eventKey(e)}: on=${s.on} style=${s.style} sound=${s.sound} vibrate=${s.vibrate} " +
                "lock=${s.lock} enabled=$notifEnabled chBlocked=${diag.blocked} popLow=${diag.popLow} canFull=$canFull -> $plan",
        )
        return plan
    }

    /**
     * The settings page's check of what really takes effect: the system's switches and, per event,
     * its channel as the system keeps it (made ready first).
     */
    fun diagnostics(ctx: Context, settings: NotifySettings): NotifyDiagnostics {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        val notifEnabled = try {
            NotificationManagerCompat.from(ctx).areNotificationsEnabled()
        } catch (_: Exception) {
            true
        }
        val filter = try {
            nm?.currentInterruptionFilter ?: NotifyRules.INTERRUPTION_FILTER_ALL
        } catch (_: Exception) {
            NotifyRules.INTERRUPTION_FILTER_ALL
        }
        val ringer = try {
            ctx.getSystemService(AudioManager::class.java)?.ringerMode ?: NotifyRules.RINGER_NORMAL
        } catch (_: Exception) {
            NotifyRules.RINGER_NORMAL
        }
        val channels = linkedMapOf<NotifyEvent, ChannelDiag>()
        for (e in NotifyEvent.entries) {
            val s = settings.events[e] ?: continue
            channels[e] = if (nm != null && waitsForNotice(ctx, nm, e)) {
                NotifyRules.channelDiag("", null, hasSound = false, groupBlocked = false, s = s, event = e)
            } else {
                channelDiag(ctx, nm, e, s)
            }
        }
        return NotifyDiagnostics(
            notifEnabled = notifEnabled,
            dndBlocking = filter > NotificationManager.INTERRUPTION_FILTER_ALL,
            ringerMode = NotifyRules.ringerModeName(ringer),
            dailySound = try { Prefs.isStandaloneDailySound(ctx) } catch (_: Exception) { false },
            aiMode = try { Prefs.isAiCallEnabled(ctx) } catch (_: Exception) { false },
            channels = channels,
        )
    }

    /** One event's channel as the system keeps it now. */
    fun channelDiag(ctx: Context, e: NotifyEvent, s: EventSetting): ChannelDiag =
        channelDiag(ctx, ctx.getSystemService(NotificationManager::class.java), e, s)

    private fun channelDiag(ctx: Context, nm: NotificationManager?, e: NotifyEvent, s: EventSetting): ChannelDiag {
        val id = try {
            channel(ctx, e)
        } catch (_: Exception) {
            NotifyRules.legacyChannelId(e)
        }
        val ch = try {
            nm?.getNotificationChannel(id)
        } catch (_: Exception) {
            null
        }
        val groupBlocked = try {
            ch?.group?.let { nm?.getNotificationChannelGroup(it)?.isBlocked } == true
        } catch (_: Exception) {
            false
        }
        return NotifyRules.channelDiag(id, ch?.importance, ch?.sound != null, groupBlocked, s, e)
    }

    fun screenOffOrLocked(ctx: Context): Boolean {
        val interactive = ctx.getSystemService(PowerManager::class.java)?.isInteractive ?: true
        val locked = ctx.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked ?: false
        return !interactive || locked
    }

    /** Mirrors the system's own test (off-hook or an in-call audio mode) for dropping notice vibration. */
    private fun phoneInCall(ctx: Context): Boolean = try {
        val mode = ctx.getSystemService(AudioManager::class.java)?.mode
        @Suppress("DEPRECATION")
        val callState = ctx.getSystemService(TelephonyManager::class.java)?.callState
        mode == AudioManager.MODE_IN_CALL || mode == AudioManager.MODE_IN_COMMUNICATION ||
            callState == TelephonyManager.CALL_STATE_OFFHOOK
    } catch (_: Exception) {
        false
    }

    /**
     * True when the phone has any ringing, dialling, or active cellular/VoIP call — including
     * normal-phone-mode calls where Bageo is not the default dialer.
     */
    fun isPhoneCallBusy(ctx: Context): Boolean {
        if (com.pixelcallai.streamer.SilentInCallService.hasLiveCalls()) return true
        val audioMode = try {
            ctx.getSystemService(AudioManager::class.java)?.mode ?: AudioManager.MODE_NORMAL
        } catch (_: Exception) {
            AudioManager.MODE_NORMAL
        }
        val callState = try {
            @Suppress("DEPRECATION")
            ctx.getSystemService(TelephonyManager::class.java)?.callState ?: TelephonyManager.CALL_STATE_IDLE
        } catch (_: Exception) {
            TelephonyManager.CALL_STATE_IDLE
        }
        val telecomInCall = try {
            ctx.getSystemService(android.telecom.TelecomManager::class.java)?.isInCall == true
        } catch (_: Exception) {
            false
        }
        return NotifyRules.isSystemCallBusy(audioMode, callState, telecomInCall)
    }

    /** One short vibration for the AI's call notice, in a call (where the system does not vibrate it). */
    fun vibrateLiveNotice(ctx: Context) {
        try {
            val am = ctx.getSystemService(AudioManager::class.java)
            val filter = ctx.getSystemService(NotificationManager::class.java)?.currentInterruptionFilter
                ?: NotifyRules.INTERRUPTION_FILTER_ALL
            if (!NotifyRules.appAlertPlan(false, true, am?.ringerMode ?: NotifyRules.RINGER_NORMAL, filter).vibrate) return
            val v = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                ctx.getSystemService(VibratorManager::class.java)?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                ctx.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
            } ?: return
            if (!v.hasVibrator()) return
            val effect = VibrationEffect.createWaveform(longArrayOf(0, 220, 110, 220), -1)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                v.vibrate(effect, VibrationAttributes.Builder().setUsage(VibrationAttributes.USAGE_NOTIFICATION).build())
            } else {
                val attrs = AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build()
                @Suppress("DEPRECATION")
                v.vibrate(effect, attrs)
            }
        } catch (e: Exception) {
            Log.w("NotifyPolicy", "live notice vibration failed: ${e.javaClass.simpleName}")
        }
    }

    /** Ring preview has its own style and timeout, but shares live-call privacy. */
    fun applyVisibility(ctx: Context, b: NotificationCompat.Builder, e: NotifyEvent): String {
        val kv = NotifySettingsStore.kv(ctx)
        val lockMode = NotifySettingsStore.event(kv, e).lock
        b.setVisibility(NotifyRules.notificationVisibility(lockMode))
        if (lockMode == "system") b.setPublicVersion(publicVersion(ctx, kv, b, e))
        return lockMode
    }

    fun decorate(
        ctx: Context,
        b: NotificationCompat.Builder,
        e: NotifyEvent,
        fullScreen: PendingIntent? = null,
    ): NotificationCompat.Builder {
        if (!BuildConfig.STANDALONE) return b
        val kv = NotifySettingsStore.kv(ctx)
        val s = NotifySettingsStore.event(kv, e)
        val diag = channelDiag(ctx, e, s)
        applyVisibility(ctx, b, e)
        if (!NotifyRules.keepFullScreen(s.style, canUseFullScreen(ctx), diag.popLow) ||
            (s.lock == "hidden" && screenOffOrLocked(ctx))
        ) {
            b.setFullScreenIntent(null, false)
        } else if (fullScreen != null) {
            b.setFullScreenIntent(fullScreen, true)
        }
        return b
    }

    /**
     * The app's own sound and vibration for a notice whose card the system does not ring for
     * (style `float`). Held back by Do Not Disturb and the ringer mode ([NotifyRules.appAlertPlan]).
     */
    fun alertLocal(ctx: Context, sound: Boolean, vibrate: Boolean) {
        if (!BuildConfig.STANDALONE || (!sound && !vibrate)) return
        val plan = try {
            NotifyRules.appAlertPlan(
                sound,
                vibrate,
                ctx.getSystemService(AudioManager::class.java)?.ringerMode ?: NotifyRules.RINGER_NORMAL,
                ctx.getSystemService(NotificationManager::class.java)?.currentInterruptionFilter
                    ?: NotifyRules.INTERRUPTION_FILTER_ALL,
            )
        } catch (_: Exception) {
            NotifyRules.AppAlertPlan(sound, vibrate)
        }
        if (plan.vibrate) vibrateLiveNotice(ctx)
        if (plan.sound) playNoticeSound(ctx)
    }

    @Volatile private var noticeTone: Ringtone? = null

    private fun playNoticeSound(ctx: Context) {
        try {
            val uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION) ?: return
            val tone = RingtoneManager.getRingtone(ctx.applicationContext, uri) ?: return
            tone.audioAttributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build()
            noticeTone?.stop()
            noticeTone = tone
            tone.play()
        } catch (e: Exception) {
            Log.w("NotifyPolicy", "notice sound failed: ${e.javaClass.simpleName}")
        }
    }

    /**
     * One write from the settings page; the event's channel is rebuilt right away (an `ai_live` change
     * in a call waits). A channel the system changed or blocked is rebuilt too, so the page's setting
     * takes effect again.
     */
    fun set(ctx: Context, group: String, field: String, value: String): Boolean {
        if (!BuildConfig.STANDALONE) return false
        val nm = ctx.getSystemService(NotificationManager::class.java)
        synchronized(lock) {
            // The old switch is carried over first, so it never overwrites this write.
            val kv = migratedKv(ctx)
            if (!NotifySettingsStore.set(kv, group, field, value)) return false
            val e = NotifySettingsStore.eventOfKey(group)
            if (e != null && nm != null) {
                ensureReady(ctx, kv, nm)
                if (!waitsForNotice(ctx, nm, e)) ensureChannel(ctx, kv, nm, e, heal = true)
            }
            return true
        }
    }

    /** No channel yet, and it is made only for a notice ([NotifyRules.madeOnDemand]). */
    private fun waitsForNotice(ctx: Context, nm: NotificationManager, e: NotifyEvent): Boolean {
        if (!NotifyRules.madeOnDemand(e)) return false
        synchronized(lock) {
            val kv = NotifySettingsStore.kv(ctx)
            ensureReady(ctx, kv, nm)
            val id = kv.get("n.${NotifyDefaults.eventKey(e)}.ch_id") ?: return true
            return nm.getNotificationChannel(id) == null
        }
    }

    /**
     * Call this once when a call has ended and its foreground notification is gone (block N, from
     * the call-end path in `CallAudioService`): applies a held `ai_live` change and retries
     * deleting the old channels that were still in use.
     */
    fun onCallEnded(ctx: Context) = applyPending(ctx)

    fun applyPending(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        synchronized(lock) {
            val kv = NotifySettingsStore.kv(ctx)
            ensureReady(ctx, kv, nm)
            ensureChannel(ctx, kv, nm, NotifyEvent.AI_LIVE)
            retireOnDemand(kv, nm)
            purgeLegacy(kv, nm)
        }
    }

    /** `ui_labels` arrived: keep the names and rename the existing channels in place. */
    fun onUiLabels(ctx: Context, labels: Map<String, String>) {
        if (!BuildConfig.STANDALONE) return
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        synchronized(lock) {
            val kv = NotifySettingsStore.kv(ctx)
            NotifySettingsStore.putLabels(kv, labels)
            renameChannels(ctx, kv, nm)
        }
    }

    /** App UI language changed: rename existing channels in place to the active App language. */
    fun relocalizeChannels(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        synchronized(lock) {
            renameChannels(ctx, NotifySettingsStore.kv(ctx), nm)
        }
    }

    private fun renameChannels(ctx: Context, kv: NotifyKv, nm: NotificationManager) {
        for (e in NotifyEvent.entries) {
            val id = kv.get("n.${NotifyDefaults.eventKey(e)}.ch_id") ?: continue
            if (nm.getNotificationChannel(id) == null) continue
            val spec = NotifyRules.specFor(NotifySettingsStore.event(kv, e), e)
            nm.createNotificationChannel(NotificationChannel(id, eventName(ctx, kv, e), spec.importance))
        }
    }

    /** Channels the app has that are not one of the eight events (ring, missed, pause, service). */
    fun legacyChannel(
        ctx: Context,
        id: String,
        name: String,
        importance: Int,
        silent: Boolean = false,
    ): String {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return id
        val channel = NotificationChannel(id, name, importance)
        if (silent) {
            channel.setSound(null, null)
            channel.enableVibration(false)
        }
        nm.createNotificationChannel(channel)
        return id
    }

    private fun legacyEventChannel(ctx: Context, e: NotifyEvent): String {
        val id = NotifyRules.legacyChannelId(e)
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return id
        val importance = if (id == "bageo_call_summaries") NotificationManager.IMPORTANCE_DEFAULT else NotificationManager.IMPORTANCE_HIGH
        val name = when (id) {
            "bageo_live_call" -> resString(ctx, "sa_channel_live_call", "Calls in progress")
            "bageo_owner_calls" -> resString(ctx, "sa_channel_owner_calls", "Priority & urgent calls")
            else -> resString(ctx, "sa_channel_summaries", "AI call summaries")
        }
        val channel = NotificationChannel(id, name, importance)
        if (e == NotifyEvent.AI_LIVE) {
            channel.setSound(null, null)
            channel.enableVibration(false)
            channel.setShowBadge(false)
            channel.lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        nm.createNotificationChannel(channel)
        return id
    }

    /** The settings, with the old `summary_notif` switch carried over once (the only reader of the old value). */
    private fun migratedKv(ctx: Context): NotifyKv {
        val kv = NotifySettingsStore.kv(ctx)
        migrateLegacy(ctx, kv)
        return kv
    }

    private fun migrateLegacy(ctx: Context, kv: NotifyKv) {
        if (NotifySettingsStore.isMigrated(kv)) return
        synchronized(lock) {
            // Checked again under the lock, so a write made in between is never put back.
            if (NotifySettingsStore.isMigrated(kv)) return
            val legacy = try {
                Prefs.isStandaloneCallSummaryNotif(ctx)
            } catch (_: Exception) {
                null
            }
            NotifySettingsStore.migrateLegacy(kv, legacy)
        }
    }

    private fun ensureReady(ctx: Context, kv: NotifyKv, nm: NotificationManager) {
        migrateLegacy(ctx, kv)
        if (reconciled) return
        reconciled = true
        for (e in NotifyRules.readyAtStart()) {
            try {
                ensureChannel(ctx, kv, nm, e, reconcile = true)
            } catch (_: Exception) {
            }
        }
        retireOnDemand(kv, nm)
        purgeLegacy(kv, nm)
    }

    private fun retireOnDemand(kv: NotifyKv, nm: NotificationManager) =
        NotifyRules.retireOnDemand(kv, activeChannelIds(nm)) { id ->
            try {
                nm.deleteNotificationChannel(id)
                true
            } catch (_: Exception) {
                false
            }
        }

    private fun ensureChannel(
        ctx: Context,
        kv: NotifyKv,
        nm: NotificationManager,
        e: NotifyEvent,
        reconcile: Boolean = false,
        heal: Boolean = false,
    ): String {
        val k = NotifyDefaults.eventKey(e)
        val setting = NotifySettingsStore.event(kv, e)
        val curId = kv.get("n.$k.ch_id")
        val existing = curId?.let { nm.getNotificationChannel(it) }
        val active = e == NotifyEvent.AI_LIVE && NotifyRules.aiLiveInUse(curId, activeChannelIds(nm))
        val spec = NotifyRules.specFor(setting, e)
        val sig = NotifyRules.signature(setting)
        // The owner set this event in Bageo (now, or during a call that held the rebuild back).
        val healNow = (heal || kv.get("n.$k.heal") != null) && existing != null &&
            NotifyRules.healOnSet(spec, actualOf(existing), setting.on)
        if (healNow) kv.remove("n.$k.drift_ok")
        val force = healNow || (
            reconcile && existing != null && kv.get("n.$k.drift_ok") != sig &&
                NotifyRules.drifted(spec, actualOf(existing))
            )
        val r = NotifyRules.resolve(kv, e, setting, active, existing != null, force)
        if (r.deferred && healNow) {
            kv.put("n.$k.heal", "1")
        } else if (!r.deferred && kv.get("n.$k.heal") != null) {
            kv.remove("n.$k.heal")
        }
        if (r.create) {
            nm.createNotificationChannel(build(ctx, kv, e, r.id, r.spec))
            // A summary may still be in the shade when its settings change.
            // Retry through the same guarded path as the original channel migration.
            if (r.deleteIds.isNotEmpty()) {
                NotifyRules.setLegacyLeft(kv, (NotifyRules.legacyLeft(kv) + r.deleteIds).distinct())
                purgeLegacy(kv, nm)
            }
            nm.getNotificationChannel(r.id)?.let {
                if (NotifyRules.drifted(r.spec, actualOf(it))) kv.put("n.$k.drift_ok", sig)
            }
        }
        return r.id
    }

    private fun actualOf(c: NotificationChannel) =
        ChannelActual(c.importance, c.sound != null, c.shouldVibrate(), c.lockscreenVisibility)

    private fun build(ctx: Context, kv: NotifyKv, e: NotifyEvent, id: String, spec: ChannelSpec): NotificationChannel {
        val channel = NotificationChannel(id, eventName(ctx, kv, e), spec.importance)
        if (!spec.sound) channel.setSound(null, null)
        channel.enableVibration(spec.vibrate)
        channel.setShowBadge(e != NotifyEvent.AI_LIVE)
        channel.lockscreenVisibility = spec.channelLockVisibility
        return channel
    }

    /** Channel ids that active notifications sit in; null when the system will not tell. */
    private fun activeChannelIds(nm: NotificationManager): Set<String>? = try {
        nm.activeNotifications.mapNotNull { it.notification.channelId }.toSet()
    } catch (_: Exception) {
        null
    }

    private fun purgeLegacy(kv: NotifyKv, nm: NotificationManager) {
        if (NotifyRules.legacyLeft(kv).isEmpty()) return
        val (now, later) = NotifyRules.legacyPurgePlan(kv, activeChannelIds(nm))
        val remaining = later + now.filter {
            try {
                nm.deleteNotificationChannel(it)
                false
            } catch (_: Exception) {
                true
            }
        }
        NotifyRules.setLegacyLeft(kv, remaining)
    }

    @Suppress("DEPRECATION")
    private fun publicVersion(
        ctx: Context,
        kv: NotifyKv,
        b: NotificationCompat.Builder,
        e: NotifyEvent,
    ): Notification {
        val built = b.build()
        // Titles may contain a caller, a question or an errand. Only the event is public.
        val pb = NotificationCompat.Builder(ctx, built.channelId ?: NotifyRules.legacyChannelId(e))
            .setSmallIcon(if (built.icon != 0) built.icon else BageoStatusIcon.NORMAL)
            .setColor(built.color).addExtras(BageoStatusIcon.extras())
            .setContentTitle(eventName(ctx, kv, e))
        return pb.build()
    }

    private fun canUseFullScreen(ctx: Context): Boolean {
        if (Build.VERSION.SDK_INT < 34) return true
        return ctx.getSystemService(NotificationManager::class.java)?.canUseFullScreenIntent() ?: false
    }

    internal fun eventName(ctx: Context, kv: NotifyKv, e: NotifyEvent): String {
        val k = NotifyDefaults.eventKey(e)
        val localized = resString(ctx, "np_evt_$k", "")
        if (localized.isNotBlank()) return localized
        NotifySettingsStore.label(kv, "evt_$k")?.let { return it }
        return FALLBACK_NAMES.getValue(e)
    }

    private fun resString(ctx: Context, name: String, fallback: String): String = try {
        val id = ctx.resources.getIdentifier(name, "string", ctx.packageName)
        if (id != 0) com.pixelcallai.streamer.Prefs.localized(ctx).getString(id) else fallback
    } catch (_: Exception) {
        fallback
    }

    private val FALLBACK_NAMES = mapOf(
        NotifyEvent.AI_LIVE to "AI on call",
        NotifyEvent.IMPORTANT_CALL to "Important caller",
        NotifyEvent.URGENT to "Urgent call",
        NotifyEvent.SCAM to "Suspected scam",
        NotifyEvent.SUMMARY to "Call summary",
        NotifyEvent.ERRAND_RESULT to "AI errand result",
        NotifyEvent.AI_QUESTION to "AI has a question",
        NotifyEvent.REMINDER to "Pending reminder",
    )
}
