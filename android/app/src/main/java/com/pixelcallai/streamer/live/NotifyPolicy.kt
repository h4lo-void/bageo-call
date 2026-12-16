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

    /** A full-screen intent only for style `full`, with the permission. */
    fun keepFullScreen(style: String, canFullScreen: Boolean): Boolean = style == "full" && canFullScreen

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

    fun specFor(s: EventSetting): ChannelSpec =
        ChannelSpec(importanceFor(s.style, s.sound, s.vibrate), s.sound, s.vibrate, channelLockVisibility(s.lock))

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
        val spec = specFor(setting)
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
    ): LiveAlert {
        if (!setting.on || !firstPublish || screenShowing || ownerOnCall) return LiveAlert.NONE
        val heads = setting.style == "full" || setting.style == "float" || setting.style == "banner"
        if (!heads && !setting.sound && !setting.vibrate) return LiveAlert.NONE
        val full = setting.style == "full"
        // The call notice is ongoing (a call-style foreground notice), and the system chip is all it
        // shows on a screen in use. So with the screen on, a short-lived second notice carries the
        // alert (banner and full: a heads-up banner), or Bageo's floating card does (float).
        val headsUp = when {
            screenLocked -> HeadsUp.NONE
            setting.style == "banner" || full -> HeadsUp.BANNER
            setting.style == "float" -> HeadsUp.CARD
            else -> HeadsUp.NONE
        }
        return LiveAlert(
            alert = true,
            fullScreen = full && canFullScreen && screenLocked && setting.lock != "hidden",
            // While a call is up Android drops the notice's vibration (it plays only a short in-call
            // beep) and the full-screen intent has not been seen to launch, so the app does both itself.
            launchScreen = full && canFullScreen && screenLocked && setting.lock != "hidden",
            vibrateInCall = setting.vibrate && inCall,
            headsUp = headsUp,
        )
    }
}

enum class HeadsUp { NONE, BANNER, CARD }

/**
 * [alert]: the post is not silenced. [fullScreen]: carry a full-screen intent.
 * [launchScreen]: also open the live call screen directly (screen off or locked, style full).
 * [vibrateInCall]: the app vibrates once itself, because the system does not during a call.
 * [headsUp]: the visible alert for a screen in use. With [HeadsUp.BANNER] the extra notice carries
 * the sound, so the ongoing one stays quiet ([quietOngoing]) and nothing rings twice.
 */
data class LiveAlert(
    val alert: Boolean,
    val fullScreen: Boolean,
    val launchScreen: Boolean = false,
    val vibrateInCall: Boolean = false,
    val headsUp: HeadsUp = HeadsUp.NONE,
) {
    val quietOngoing: Boolean get() = headsUp == HeadsUp.BANNER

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

    fun isOn(ctx: Context, e: NotifyEvent): Boolean {
        if (!BuildConfig.STANDALONE) return true
        return NotifySettingsStore.event(migratedKv(ctx), e).on
    }

    /** What the first post of an AI call's notice does (see [NotifyRules.liveAlert]). */
    fun liveAlert(ctx: Context, firstPublish: Boolean, screenShowing: Boolean, ownerOnCall: Boolean): LiveAlert {
        if (!BuildConfig.STANDALONE) return LiveAlert.NONE
        val s = NotifySettingsStore.event(migratedKv(ctx), NotifyEvent.AI_LIVE)
        val canFull = canUseFullScreen(ctx)
        val plan = NotifyRules.liveAlert(
            s, firstPublish, screenShowing, ownerOnCall, canFull,
            screenLocked = screenOffOrLocked(ctx), inCall = phoneInCall(ctx),
        )
        if (firstPublish) {
            Log.i(
                "NotifyPolicy",
                "ai_live first post: style=${s.style} canFullScreen=$canFull alert=${plan.alert} " +
                    "fsi=${plan.fullScreen} launch=${plan.launchScreen} appVibrate=${plan.vibrateInCall} " +
                    "showing=$screenShowing owner=$ownerOnCall",
            )
        }
        return plan
    }

    private fun screenOffOrLocked(ctx: Context): Boolean {
        val interactive = ctx.getSystemService(PowerManager::class.java)?.isInteractive ?: true
        val locked = ctx.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked ?: false
        return !interactive || locked
    }

    /** Mirrors the system's own test (off-hook or an in-call audio mode) for dropping notice vibration. */
    private fun phoneInCall(ctx: Context): Boolean = try {
        val mode = ctx.getSystemService(AudioManager::class.java)?.mode
        mode == AudioManager.MODE_IN_CALL || mode == AudioManager.MODE_IN_COMMUNICATION ||
            ctx.getSystemService(TelephonyManager::class.java)?.callState == TelephonyManager.CALL_STATE_OFFHOOK
    } catch (_: Exception) {
        false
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
        applyVisibility(ctx, b, e)
        if (!NotifyRules.keepFullScreen(s.style, canUseFullScreen(ctx)) ||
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

    /** One write from the settings page; the event's channel is rebuilt right away (an `ai_live` change in a call waits). */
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
                ensureChannel(ctx, kv, nm, e)
            }
            return true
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
            val spec = NotifyRules.specFor(NotifySettingsStore.event(kv, e))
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
        for (e in NotifyEvent.entries) {
            try {
                ensureChannel(ctx, kv, nm, e, reconcile = true)
            } catch (_: Exception) {
            }
        }
        purgeLegacy(kv, nm)
    }

    private fun ensureChannel(
        ctx: Context,
        kv: NotifyKv,
        nm: NotificationManager,
        e: NotifyEvent,
        reconcile: Boolean = false,
    ): String {
        val k = NotifyDefaults.eventKey(e)
        val setting = NotifySettingsStore.event(kv, e)
        val curId = kv.get("n.$k.ch_id")
        val existing = curId?.let { nm.getNotificationChannel(it) }
        val active = e == NotifyEvent.AI_LIVE && NotifyRules.aiLiveInUse(curId, activeChannelIds(nm))
        val spec = NotifyRules.specFor(setting)
        val sig = NotifyRules.signature(setting)
        val force = reconcile && existing != null && kv.get("n.$k.drift_ok") != sig &&
            NotifyRules.drifted(spec, actualOf(existing))
        val r = NotifyRules.resolve(kv, e, setting, active, existing != null, force)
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
