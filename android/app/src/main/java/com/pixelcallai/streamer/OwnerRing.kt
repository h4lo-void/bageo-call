// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import com.pixelcallai.streamer.live.NotifyPolicy
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.media.ToneGenerator
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat

/**
 * Standalone: a ringing call goes back to the owner. Bageo is the phone app and Android
 * leaves the ring to it (IN_CALL_SERVICE_RINGING), so a call the AI does not take would
 * otherwise ring unseen and unheard. This rings and vibrates as the phone's ringer and Do
 * Not Disturb allow, opens the call screen (also over the lock screen), posts a call
 * notification with answer and decline, and after a call the owner did not take, a
 * missed-call notice.
 *
 * It needs neither [CallAudioService] nor the agent, and keeps nothing on disk (it works
 * before the first unlock). [SilentInCallService] hands calls over when the call service
 * never took them; [CallAudioService] when the AI could not answer. Both go through here,
 * so a call rings once. Main thread.
 */
object OwnerRing {
    const val ACTION_ANSWER = "com.pixelcallai.streamer.OWNER_RING_ANSWER"
    const val ACTION_DECLINE = "com.pixelcallai.streamer.OWNER_RING_DECLINE"

    /** OwnerCallActivity's screen for a call that rings for the owner. */
    const val SCREEN_INCOMING = "incoming"
    private const val SCREEN_IN_CALL = "in_call"
    private const val SCREEN_INCOMING_WHITELIST = "incoming_whitelist"
    private const val SCREEN_DIALER = "dialer"

    /**
     * What OwnerCallActivity does once it is on screen, for a notification button that
     * opens it ([callScreenAction]): the screen opens first, then the call is answered or
     * taken over, so the owner always has the call controls (and the hang-up button).
     */
    const val EXTRA_DO = "bageo_do"
    /** Answer the call that rings for the owner here ([answer]). */
    const val DO_ANSWER_RING = "answer_ring"
    /** Answer the whitelist call that rings directly ([CallAudioService.answerWhitelistForOwner]). */
    const val DO_ANSWER_WHITELIST = "answer_whitelist"
    /** Take the AI's call over ([CallAudioService.requestOwnerTakeover]). */
    const val DO_TAKEOVER = "takeover"

    /** The call the call screen shows (its instance in [SilentInCallService]; 0 = not known). */
    const val EXTRA_CALL = "call_instance"

    /** The call the call screen shows while it is on screen; null when it is not. */
    @Volatile
    private var screenCall: Long? = null

    /**
     * OwnerCallActivity came on screen showing call [instanceId], or left it (null). The ring
     * notices of that call (this one's and [CallAudioService]'s) drop their heads-up banner at
     * once, which would cover the screen's answer button and the number, and get it back only
     * once the screen has stayed away a moment (a rotation re-creates the screen).
     */
    fun setCallScreenShowing(instanceId: Long?) {
        val before = screenCall
        screenCall = instanceId
        if (before == instanceId || !BuildConfig.STANDALONE) return
        main.removeCallbacks(refreshScreenNotices)
        if (instanceId != null) main.post(refreshScreenNotices) else main.postDelayed(refreshScreenNotices, SCREEN_GONE_MS)
    }

    /** The call screen is on screen and already shows call [instanceId] (a known one). */
    fun isCallScreenShowing(instanceId: Long): Boolean =
        instanceId != 0L && screenCall == instanceId

    /** The call screen is on screen for call [instanceId], or either of them is not known yet (0). */
    fun callScreenShows(instanceId: Long): Boolean {
        val shown = screenCall ?: return false
        return instanceId == 0L || shown == 0L || shown == instanceId
    }

    /** The silent channel of a ring notice while the call screen is up: in the shade, no banner. */
    fun quietCallChannel(ctx: Context): String = NotifyPolicy.legacyChannel(
        ctx,
        RING_SCREEN_CHANNEL_ID,
        text(ctx, "sa_channel_live_call", "Calls in progress"),
        NotificationManager.IMPORTANCE_LOW,
        silent = true,
    )

    /** The screen is on and in use: a ring notice may bring its banner back (the screen off, it stays quiet). */
    fun screenInUse(ctx: Context): Boolean = try {
        ctx.getSystemService(PowerManager::class.java)?.isInteractive != false
    } catch (_: Exception) {
        true
    }

    private val refreshScreenNotices = Runnable {
        val ctx = appContext
        val h = alertFor
        if (ctx != null && h != null) {
            val quiet = isCallScreenShowing(h.instanceId)
            if (quiet != ringNoticeQuiet && (quiet || screenInUse(ctx))) postRingNotification(ctx, h, false)
        }
        CallAudioService.onCallScreenChanged()
    }

    /** The ring notice posted last is the quiet one (no banner, no full-screen screen). */
    private var ringNoticeQuiet = false
    private const val SCREEN_GONE_MS = 1_000L

    private const val TAG = "OwnerRing"
    private const val RING_CHANNEL_ID = "bageo_incoming_ring"
    /** The ring notice while the call screen is up: in the shade, no heads-up banner. */
    private const val RING_SCREEN_CHANNEL_ID = "bageo_incoming_ring_screen"
    @Volatile
    private var appContext: Context? = null
    private const val MISSED_CHANNEL_ID = "bageo_missed_calls"
    /** The channel a call the AI could not answer always used. */
    private const val AI_MISSED_CHANNEL_ID = "bageo_ai_missed"
    private const val NOTIF_MISSED_ID = 45
    private const val NOTIF_RING_ID = 46
    private val VIBRATION = longArrayOf(0L, 1_000L, 1_000L)
    /** AudioAttributes.FLAG_BYPASS_INTERRUPTION_POLICY (a system flag; privileged apps may set it). */
    private const val FLAG_BYPASS_INTERRUPTION_POLICY = 1 shl 6
    private val RING_RECHECK_MS = longArrayOf(300L, 1_000L)
    /** ToneGenerator volume (0 to 100) of the call-waiting tone. */
    private const val WAITING_TONE_VOLUME = 80
    /** A ring volume raised from zero for an alert, kept until it is put back (device-protected). */
    private const val RAISE_PREFS = "bageo_ring_raise"
    private const val KEY_RAISED_FROM = "from"
    private const val KEY_RAISED_TO = "to"
    private const val KEY_RAISED_QUIET = "ai_quiet"

    private val main = Handler(Looper.getMainLooper())

    /** The calls handed to the owner and not ended yet (main thread). */
    private val calls = HandedCalls()
    /** Some call was handed to the owner and has not ended yet (read from any thread). */
    @Volatile
    private var anyHanded = false
    /** The handed call the alert is for now; null when no handed call alerts. */
    private var alertFor: HandedCalls.Handed? = null
    /** The alert plays the call-waiting tone (another call was up when it started). */
    private var alertWaiting = false
    /** [CallAudioService]'s owner flag was set here; cleared once no call is left. */
    private var ownerFlagSet = false
    private var ringtone: Ringtone? = null
    private var waitingTone: ToneGenerator? = null
    private var vibrator: Vibrator? = null
    /** Ring volume before an alert raised it from zero; put back when the alert stops. */
    private var ringVolumeBefore: Int? = null

    /** A ringing call was handed to the owner and has not ended yet. */
    fun isHandedToOwner(): Boolean = anyHanded

    /**
     * Ring the owner for the ringing call [instanceId]. [aiMissed]: the phone is in AI mode
     * and the AI did not take the call (the screen and notices say so). [emergency]: an
     * emergency service calling back (or any call within an hour of an emergency call),
     * which alerts past Do Not Disturb and silence ([RingHandoffRules.Kind.EMERGENCY]). A
     * second hand-over of the same ring does nothing. Another call handed while the owner
     * is on a call (or, for an emergency, while one still rings) alerts too: its own ring
     * notice and screen, and the call-waiting tone in the earpiece while a call is up
     * ([HandedCalls.add]).
     */
    fun handToOwner(
        context: Context,
        instanceId: Long,
        callerId: String,
        aiMissed: Boolean,
        why: String,
        emergency: Boolean = false,
    ) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        appContext = ctx
        if (Looper.myLooper() != Looper.getMainLooper()) {
            main.post { handToOwner(ctx, instanceId, callerId, aiMissed, why, emergency) }
            return
        }
        val h = calls.add(instanceId, callerId, aiMissed, emergency)
        if (h == null) {
            Log.i(TAG, "call already rings for the owner ($why) instance=$instanceId")
            return
        }
        anyHanded = true
        // The AI stays off this call, also when the owner answers it.
        ownerFlagSet = true
        CallAudioService.setOwnerHandlingCall(true)
        if (Prefs.isAiCallEnabled(ctx)) {
            // The ring was silenced for the AI: give the owner the phone's sound back.
            val guard = LocalAudioGuard(ctx)
            guard.stopHoldLoop()
            guard.restoreForOwnCall()
        }
        SilentInCallService.unmuteOwnCall()
        alertHanded(ctx, h)
        openCallScreen(ctx, SCREEN_INCOMING, h)
        Log.w(
            TAG,
            "ringing call handed to the owner ($why) instance=$instanceId ai_missed=$aiMissed " +
                "emergency=$emergency waiting=$alertWaiting",
        )
    }

    /** Alert for handed call [h]: ring (or the call-waiting tone), vibration and its ring notice. */
    private fun alertHanded(ctx: Context, h: HandedCalls.Handed) {
        val waiting = SilentInCallService.hasEstablishedCall() == true
        startAlert(
            ctx,
            h.caller,
            if (h.emergency) RingHandoffRules.Kind.EMERGENCY else RingHandoffRules.Kind.ORDINARY,
            otherCallUp = waiting,
        )
        val fresh = alertFor != null && alertFor !== h
        alertFor = h
        alertWaiting = waiting
        postRingNotification(ctx, h, fresh)
    }

    /**
     * The handed calls changed: alert for the one that still rings (another one than before,
     * or the same one now that no other call is up: the ringtone instead of the call-waiting
     * tone), or stop when none rings.
     */
    private fun refreshAlert(ctx: Context) {
        val now = calls.alerting()
        if (now == null) {
            if (alertFor != null) stopAlert(ctx)
            alertFor = null
            return
        }
        val waiting = SilentInCallService.hasEstablishedCall() == true
        if (now !== alertFor || waiting != alertWaiting) alertHanded(ctx, now)
    }

    /**
     * [CallAudioService]'s whitelist call that rings the owner directly, and the urgent
     * prompt during an AI call: the same ring and vibration as a call handed here, as an
     * important alert ([RingHandoffRules.Kind.IMPORTANT]: it gets through the silent AI
     * mode's own silence only). Its own screen and notice stay [CallAudioService]'s.
     * [playSound] / [vibrate]: the event's own sound and vibration settings; with neither, nothing plays.
     */
    fun startImportantAlert(context: Context, callerId: String, playSound: Boolean = true, vibrate: Boolean = true) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        onMain {
            if (!playSound && !vibrate) {
                stopAlert(ctx, keepNotification = true)
                Log.i(TAG, "owner ring: important alert with sound and vibration off — nothing plays")
            } else {
                startAlert(ctx, callerId, RingHandoffRules.Kind.IMPORTANT, playSound = playSound, allowVibrate = vibrate)
            }
        }
    }

    /** Stop the ring and vibration (of [startImportantAlert], or of a call handed here). */
    fun stopImportantAlert(context: Context) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        onMain { stopAlert(ctx, keepNotification = true) }
    }

    /**
     * The owner answers the call that rings for them: call [instanceId] only, and only
     * while it still rings (0 = the call that rings). [openScreen]: show the call screen.
     */
    fun answer(context: Context, openScreen: Boolean = true, instanceId: Long = 0L) {
        val ctx = context.applicationContext
        onMain {
            // A button that names no call: the call the ring notice and screen are about.
            val target = instanceId.takeIf { it != 0L } ?: calls.alerting()?.instanceId ?: 0L
            val ok = SilentInCallService.answerForOwner(target)
            val h = if (ok) calls.settle(target) else calls.find(target)
            if (ok) {
                if (anyHanded) refreshAlert(ctx) else stopAlert(ctx)
            }
            Log.i(TAG, "owner answered instance=$target ok=$ok")
            if (openScreen) openCallScreen(ctx, SCREEN_IN_CALL, h)
        }
    }

    /** The owner declines the call that rings for them (call [instanceId] only; 0 = the call that rings). */
    fun decline(context: Context, instanceId: Long = 0L) {
        val ctx = context.applicationContext
        onMain {
            val target = instanceId.takeIf { it != 0L } ?: calls.alerting()?.instanceId ?: 0L
            val ok = SilentInCallService.rejectRinging(byOwner = true, instanceId = target)
            if (anyHanded) {
                if (ok) {
                    calls.settle(target)
                    refreshAlert(ctx)
                }
            } else {
                stopAlert(ctx)
            }
            Log.i(TAG, "owner declined instance=$target ok=$ok")
        }
    }

    /** Call [instanceId] is up (answered here, on a headset, or by Telecom): it rings no more. */
    fun onCallActive(context: Context, instanceId: Long) {
        if (!anyHanded) return
        calls.settle(instanceId.takeIf { it != 0L } ?: return) ?: return
        refreshAlert(context.applicationContext)
    }

    /**
     * Call [instanceId] ended. A handed call that was neither answered nor declined gets a
     * missed-call notice; another handed call that still rings alerts on (the ringtone once
     * no other call is up). A call the owner answered next to another one ended: the call
     * put on hold for it comes back. With [noCallsLeft] the owner flag goes, and an AI
     * phone gets its call service back (it mutes the phone again).
     */
    fun onCallRemoved(context: Context, instanceId: Long, noCallsLeft: Boolean) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        val gone = calls.remove(instanceId, noCallsLeft)
        for (h in gone) {
            if (!h.settled) {
                showMissed(ctx, h.caller, h.aiMissed)
                Log.i(TAG, "call that rang for the owner was not taken instance=${h.instanceId}")
            }
        }
        anyHanded = !calls.isEmpty
        if (gone.isNotEmpty() || alertFor != null) {
            if (calls.alerting() == null) {
                stopAlert(ctx)
                alertFor = null
            } else {
                refreshAlert(ctx)
            }
        }
        if (!noCallsLeft && calls.alerting() == null && gone.any { it.settled }) {
            // The owner answered a second call (the first one went on hold) and it ended.
            val back = SilentInCallService.resumeHeldCallForOwner()
            if (back != 0L) openCallScreen(ctx, SCREEN_IN_CALL, calls.find(back)?.takeIf { it.instanceId == back }, back)
        }
        if (noCallsLeft && ownerFlagSet) {
            ownerFlagSet = false
            CallAudioService.setOwnerHandlingCall(false)
            if (Prefs.isAiCallEnabled(ctx) && !CallAudioService.isRunning()) CallAudioService.ensureArmed(ctx)
        }
        if (noCallsLeft) PhoneModeManager.releaseSilenceIfPending(ctx)
    }

    private fun onMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else main.post(block)
    }

    // ------------------------------------------------------------- ring and vibrate

    /**
     * [otherCallUp]: another call is up, so the sound is the call-waiting tone in the
     * earpiece ([RingHandoffRules.soundFor]); a ring volume Bageo set to zero is still
     * raised for an alert that passes silence (the ringtone once that call ends).
     */
    private fun startAlert(
        ctx: Context,
        callerId: String,
        kind: RingHandoffRules.Kind,
        otherCallUp: Boolean = false,
        playSound: Boolean = true,
        allowVibrate: Boolean = true,
    ) {
        stopAlert(ctx, keepNotification = true)
        val ringer = when (ringerMode(ctx)) {
            AudioManager.RINGER_MODE_SILENT -> RingHandoffRules.Ringer.SILENT
            AudioManager.RINGER_MODE_VIBRATE -> RingHandoffRules.Ringer.VIBRATE
            else -> RingHandoffRules.Ringer.NORMAL
        }
        val vibrateForCalls = try {
            Settings.System.getInt(ctx.contentResolver, "vibrate_when_ringing", 1) != 0
        } catch (_: Exception) {
            true
        }
        val dndAllows = dndAllowsCall(ctx, callerId)
        // The silent AI mode, including a release that has not finished: the ring volume
        // and Do Not Disturb are Bageo's, not the owner's.
        val aiQuiet = isAiQuiet(ctx)
        val ownerBefore = if (kind == RingHandoffRules.Kind.ORDINARY && aiQuiet) ownerBeforeQuiet(ctx) else null
        val alert = RingHandoffRules.alertFor(kind, ringer, dndAllows, vibrateForCalls, aiQuiet, ownerBefore)
        Log.i(
            TAG,
            "owner ring: kind=$kind ringer=$ringer dnd_allows=$dndAllows ai_quiet=$aiQuiet " +
                "sound=${alert.sound} vibrate=${alert.vibrate} pass_silence=${alert.passSilence} other_call_up=$otherCallUp " +
                "setting_sound=$playSound setting_vibrate=$allowVibrate",
        )
        val sound = if (playSound) RingHandoffRules.soundFor(alert, otherCallUp) else RingHandoffRules.Sound.NONE
        when (sound) {
            RingHandoffRules.Sound.RINGTONE -> playRingtone(ctx, alert.passSilence)
            RingHandoffRules.Sound.CALL_WAITING_TONE -> {
                if (alert.passSilence) raiseRingVolume(ctx)
                playWaitingTone()
            }
            RingHandoffRules.Sound.NONE -> {}
        }
        if (alert.vibrate && allowVibrate) vibrate(ctx, alert.passSilence)
    }

    /** The call-waiting tone in the earpiece, repeated until the alert stops (as the phone app does). */
    private fun playWaitingTone() {
        try {
            val tone = ToneGenerator(AudioManager.STREAM_VOICE_CALL, WAITING_TONE_VOLUME)
            if (tone.startTone(ToneGenerator.TONE_SUP_CALL_WAITING)) {
                waitingTone = tone
            } else {
                tone.release()
                Log.w(TAG, "call-waiting tone did not start")
            }
        } catch (e: Exception) {
            Log.w(TAG, "call-waiting tone failed: ${e.message}")
        }
    }

    private fun isAiQuiet(ctx: Context): Boolean =
        aiQuietForAlert(
            Prefs.isAiCallEnabled(ctx),
            Prefs.isStandaloneDailySound(ctx),
            Prefs.isSilenceReleasePending(ctx),
        )

    /** The owner's ringer and Do Not Disturb from before AI answering; null when none was saved. */
    private fun ownerBeforeQuiet(ctx: Context): RingHandoffRules.OwnerBefore? {
        val mode = Prefs.ownerRingerBeforeAi(ctx) ?: return null
        return RingHandoffRules.OwnerBefore(
            RingHandoffRules.ringerOf(mode, AudioManager.RINGER_MODE_SILENT, AudioManager.RINGER_MODE_VIBRATE),
            Prefs.ownerDndAllowsBeforeAi(ctx),
        )
    }

    /**
     * At start: a ring volume an alert raised from zero and could not put back (the app
     * was stopped while it rang) goes back to zero, as long as it is still the raised one
     * and the phone is still in the mode it was raised in ([RingHandoffRules.ringVolumeToRestore]).
     */
    fun restoreLeftRingVolume(context: Context) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        onMain {
            if (ringVolumeBefore != null) return@onMain
            try {
                val prefs = raisePrefs(ctx)
                val from = prefs.getInt(KEY_RAISED_FROM, -1)
                val to = prefs.getInt(KEY_RAISED_TO, -1)
                if (from < 0 || to < 0) return@onMain
                val am = ctx.getSystemService(AudioManager::class.java) ?: return@onMain
                val current = am.getStreamVolume(AudioManager.STREAM_RING)
                val sameMode = prefs.getBoolean(KEY_RAISED_QUIET, false) == isAiQuiet(ctx)
                RingHandoffRules.ringVolumeToRestore(from, to, current, sameMode)?.let { v ->
                    am.setStreamVolume(AudioManager.STREAM_RING, v, 0)
                    Log.i(TAG, "ring volume $current -> $v (left raised by an alert before a restart)")
                }
                prefs.edit().clear().commit()
            } catch (e: Exception) {
                Log.w(TAG, "left ring volume check failed: ${e.message}")
            }
        }
    }

    private fun raisePrefs(ctx: Context) =
        ctx.createDeviceProtectedStorageContext().getSharedPreferences(RAISE_PREFS, Context.MODE_PRIVATE)

    private fun stopAlert(ctx: Context, keepNotification: Boolean = false) {
        ringtone?.let { r ->
            try {
                if (r.isPlaying) r.stop()
            } catch (_: Exception) {
            }
        }
        ringtone = null
        waitingTone?.let { t ->
            try {
                t.stopTone()
                t.release()
            } catch (_: Exception) {
            }
        }
        waitingTone = null
        ringVolumeBefore?.let { before ->
            ringVolumeBefore = null
            try {
                // The raise was only for this ring. Do Not Disturb is not changed here.
                ctx.getSystemService(AudioManager::class.java)?.setStreamVolume(AudioManager.STREAM_RING, before, 0)
                raisePrefs(ctx).edit().clear().commit()
            } catch (e: Exception) {
                Log.w(TAG, "ring volume not put back: ${e.message}")
            }
        }
        vibrator?.let { v ->
            try {
                v.cancel()
            } catch (_: Exception) {
            }
        }
        vibrator = null
        if (!keepNotification) {
            try {
                ctx.getSystemService(NotificationManager::class.java)?.cancel(NOTIF_RING_ID)
            } catch (_: Exception) {
            }
        }
    }

    private fun ringerMode(ctx: Context): Int = try {
        ctx.getSystemService(AudioManager::class.java)?.ringerMode ?: AudioManager.RINGER_MODE_NORMAL
    } catch (_: Exception) {
        AudioManager.RINGER_MODE_NORMAL
    }

    /** Do Not Disturb lets this call ring (no Do Not Disturb, or its call rules allow it). */
    private fun dndAllowsCall(ctx: Context, callerId: String): Boolean {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return true
        val filter = try {
            nm.currentInterruptionFilter
        } catch (_: Exception) {
            NotificationManager.INTERRUPTION_FILTER_UNKNOWN
        }
        return when (filter) {
            NotificationManager.INTERRUPTION_FILTER_ALL, NotificationManager.INTERRUPTION_FILTER_UNKNOWN -> true
            NotificationManager.INTERRUPTION_FILTER_PRIORITY -> priorityAllowsCall(nm, callerId)
            else -> false
        }
    }

    private fun priorityAllowsCall(nm: NotificationManager, callerId: String): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && callerId.isNotBlank()) {
            try {
                // Starred contacts, repeat callers and the rest of the phone's call rules.
                return nm.matchesCallFilter(Uri.fromParts("tel", callerId, null))
            } catch (e: Exception) {
                Log.w(TAG, "call filter check failed: ${e.message}")
            }
        }
        return try {
            val policy = nm.notificationPolicy
            (policy.priorityCategories and NotificationManager.Policy.PRIORITY_CATEGORY_CALLS) != 0 &&
                policy.priorityCallSenders == NotificationManager.Policy.PRIORITY_SENDERS_ANY
        } catch (_: Exception) {
            false
        }
    }

    /**
     * The phone's ringtone at the ring volume. [passSilence]: it asks to pass Do Not
     * Disturb (Bageo is a privileged phone app; Android ignores it otherwise), and a ring
     * volume at zero is raised to the owner's own ring volume for as long as it rings.
     */
    private fun playRingtone(ctx: Context, passSilence: Boolean) {
        try {
            val uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE) ?: return
            val r = RingtoneManager.getRingtone(ctx, uri) ?: return
            val attrs = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            if (passSilence) {
                raiseRingVolume(ctx)
                attrs.setFlags(FLAG_BYPASS_INTERRUPTION_POLICY)
            }
            r.audioAttributes = attrs.build()
            r.isLooping = true
            r.play()
            ringtone = r
        } catch (e: Exception) {
            Log.w(TAG, "ringtone failed: ${e.message}")
        }
    }

    /**
     * Ring volume zero (the silent AI mode set it): raise it for this ring only. The volume
     * it had is written down first, so a stopped app still puts it back at its next start
     * ([restoreLeftRingVolume]).
     */
    private fun raiseRingVolume(ctx: Context) {
        try {
            val am = ctx.getSystemService(AudioManager::class.java) ?: return
            val now = am.getStreamVolume(AudioManager.STREAM_RING)
            if (now > 0) return
            val max = am.getStreamMaxVolume(AudioManager.STREAM_RING)
            val target = PhoneModeManager.savedNormalVolume(ctx, PhoneModeManager.KEY_RING)?.takeIf { it in 1..max }
                ?: PhoneModeManager.defaultVolume(max)
            raisePrefs(ctx).edit()
                .putInt(KEY_RAISED_FROM, now)
                .putInt(KEY_RAISED_TO, target)
                .putBoolean(KEY_RAISED_QUIET, isAiQuiet(ctx))
                .commit()
            am.setStreamVolume(AudioManager.STREAM_RING, target, 0)
            ringVolumeBefore = now
            Log.i(TAG, "ring volume $now -> $target while the owner is alerted")
            // The audio guard's restore for the owner runs on its own thread and may put
            // the saved (zero) volume back just after this: raise it again if so.
            for (delayMs in RING_RECHECK_MS) {
                main.postDelayed({
                    if ((ringtone != null || waitingTone != null) && ringVolumeBefore != null) {
                        try {
                            if (am.getStreamVolume(AudioManager.STREAM_RING) == 0) {
                                am.setStreamVolume(AudioManager.STREAM_RING, target, 0)
                                Log.i(TAG, "ring volume set to $target again")
                            }
                        } catch (_: Exception) {
                        }
                    }
                }, delayMs)
            }
        } catch (e: Exception) {
            Log.w(TAG, "ring volume not raised: ${e.message}")
        }
    }

    /**
     * [passSilence]: the vibration asks to pass Do Not Disturb and a silent ringer
     * (honored for privileged apps on Android 13 and later).
     */
    private fun vibrate(ctx: Context, passSilence: Boolean) {
        try {
            val found = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                ctx.getSystemService(VibratorManager::class.java)?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                ctx.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
            }
            val v = found ?: return
            if (!v.hasVibrator()) return
            val effect = VibrationEffect.createWaveform(VIBRATION, 0)
            if (passSilence && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                val attrs = VibrationAttributes.Builder()
                    .setUsage(VibrationAttributes.USAGE_RINGTONE)
                    .setFlags(
                        VibrationAttributes.FLAG_BYPASS_INTERRUPTION_POLICY,
                        VibrationAttributes.FLAG_BYPASS_INTERRUPTION_POLICY,
                    )
                    .build()
                v.vibrate(effect, attrs)
            } else {
                val attrs = AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build()
                @Suppress("DEPRECATION")
                v.vibrate(effect, attrs)
            }
            vibrator = v
        } catch (e: Exception) {
            Log.w(TAG, "vibration failed: ${e.message}")
        }
    }

    // ------------------------------------------------------------- screen and notices

    private fun text(ctx: Context, name: String, fallback: String): String = try {
        val id = ctx.resources.getIdentifier(name, "string", ctx.packageName)
        if (id != 0) Prefs.localized(ctx).getString(id) else fallback
    } catch (_: Exception) {
        fallback
    }

    /** The call screen for handed call [h] (call [instanceId]; 0 = not known). */
    private fun callScreenIntent(
        ctx: Context,
        screen: String,
        h: HandedCalls.Handed?,
        instanceId: Long = h?.instanceId ?: 0L,
    ): Intent = Intent().apply {
        setClassName(ctx, "com.pixelcallai.streamer.OwnerCallActivity")
        putExtra("mode", screen)
        putExtra("caller_id", h?.caller.orEmpty())
        putExtra("caller_name", "")
        putExtra("reason", "")
        putExtra("urgent_id", "")
        putExtra("ai_missed", h?.aiMissed == true)
        putExtra(EXTRA_CALL, instanceId)
        addFlags(
            Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_SINGLE_TOP or
                Intent.FLAG_ACTIVITY_CLEAR_TOP,
        )
    }

    private fun openCallScreen(
        ctx: Context,
        screen: String,
        h: HandedCalls.Handed?,
        instanceId: Long = h?.instanceId ?: 0L,
    ) {
        try {
            ctx.startActivity(callScreenIntent(ctx, screen, h, instanceId))
        } catch (e: Exception) {
            // The notification's full-screen intent still shows the call.
            Log.w(TAG, "call screen failed: ${e.message}")
        }
    }

    /**
     * A notification button that opens the call screen and then does [doWhat] there
     * ([EXTRA_DO]). An activity PendingIntent, not a broadcast or a service that opens the
     * screen afterwards: Android 12 and later block screens opened that way. [requestCode]
     * keeps each button its own PendingIntent.
     */
    fun callScreenAction(
        context: Context,
        requestCode: Int,
        doWhat: String,
        callerId: String,
        callerName: String = "",
        urgentId: String = "",
        aiMissed: Boolean = false,
        instanceId: Long = 0L,
        reason: String = "",
    ): PendingIntent {
        val i = Intent().apply {
            setClassName(context, "com.pixelcallai.streamer.OwnerCallActivity")
            // Its own action, so it never replaces the screen's other PendingIntents.
            action = "com.pixelcallai.streamer.CALL_SCREEN_$doWhat"
            // Answer: the ringing screen stays until the call is up; take over: the call controls.
            putExtra(
                "mode",
                when (doWhat) {
                    DO_TAKEOVER -> SCREEN_IN_CALL
                    DO_ANSWER_WHITELIST -> SCREEN_INCOMING_WHITELIST
                    else -> SCREEN_INCOMING
                },
            )
            putExtra(EXTRA_CALL, instanceId)
            putExtra("caller_id", callerId)
            putExtra("caller_name", callerName)
            putExtra("reason", reason)
            putExtra("urgent_id", urgentId)
            putExtra("ai_missed", aiMissed)
            putExtra(EXTRA_DO, doWhat)
            addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP,
            )
        }
        return PendingIntent.getActivity(
            context,
            requestCode,
            i,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun actionIntent(ctx: Context, action: String, code: Int, instanceId: Long): PendingIntent =
        PendingIntent.getBroadcast(
            ctx,
            code,
            Intent(ctx, OwnerRingActionReceiver::class.java).setAction(action).putExtra(EXTRA_CALL, instanceId),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    /** The ring notice of handed call [h]; [fresh]: another call's notice is replaced (it alerts anew). */
    private fun postRingNotification(ctx: Context, h: HandedCalls.Handed, fresh: Boolean) {
        val caller = h.caller
        val aiMissed = h.aiMissed
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        // The call's own screen is up: the notice stays in the shade without a heads-up banner
        // (which would cover the screen's answer button and the number).
        val quiet = isCallScreenShowing(h.instanceId)
        // The ring and vibration come from Bageo itself, as the phone's settings allow.
        // Banner to quiet: a new post, since an update can leave the banner up.
        val drop = fresh || (quiet && !ringNoticeQuiet)
        ringNoticeQuiet = quiet
        val channelId = if (quiet) {
            quietCallChannel(ctx)
        } else {
            NotifyPolicy.legacyChannel(
                ctx,
                RING_CHANNEL_ID,
                text(ctx, "sa_channel_incoming", "Incoming calls"),
                NotificationManager.IMPORTANCE_HIGH,
                silent = true,
            )
        }
        val screen = PendingIntent.getActivity(
            ctx,
            210,
            callScreenIntent(ctx, SCREEN_INCOMING, h),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val display = caller.ifBlank { text(ctx, "sa_call_unknown", "Unknown caller") }
        val body = if (aiMissed) {
            text(ctx, "sa_ai_missed_ringing_text", "Your phone is ringing so you can answer")
        } else {
            text(ctx, "sa_incoming_title", "Incoming call")
        }
        val b = NotificationCompat.Builder(ctx, channelId)
            .setSmallIcon(BageoStatusIcon.NORMAL).setColor(BageoStatusIcon.accent(ctx)).addExtras(BageoStatusIcon.extras())
            .setContentTitle(display)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(if (quiet) NotificationCompat.PRIORITY_LOW else NotificationCompat.PRIORITY_MAX)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOnlyAlertOnce(quiet)
            .setContentIntent(screen)
            .setOngoing(true)
            .setAutoCancel(false)
            .addAction(
                android.R.drawable.ic_menu_call,
                text(ctx, "sa_btn_answer", "Answer"),
                callScreenAction(ctx, 211, DO_ANSWER_RING, caller, aiMissed = aiMissed, instanceId = h.instanceId),
            )
            .addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                text(ctx, "sa_btn_hangup", "Hang up"),
                actionIntent(ctx, ACTION_DECLINE, 212, h.instanceId),
            )
        if (!quiet) b.setFullScreenIntent(screen, true)
        try {
            // A new post, so the system shows it (and its full-screen screen) again.
            if (drop) nm.cancel(NOTIF_RING_ID)
            nm.notify(NOTIF_RING_ID, b.build())
        } catch (e: Exception) {
            Log.w(TAG, "call notification failed: ${e.message}")
        }
    }

    private fun showMissed(ctx: Context, number: String, aiMissed: Boolean) {
        if (!NotifyPolicy.allOn(ctx)) return
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        val channelId = if (aiMissed) AI_MISSED_CHANNEL_ID else MISSED_CHANNEL_ID
        NotifyPolicy.legacyChannel(
            ctx,
            channelId,
            if (aiMissed) {
                text(ctx, "sa_channel_ai_missed", "Calls AI couldn't answer")
            } else {
                text(ctx, "sa_channel_missed", "Missed calls")
            },
            NotificationManager.IMPORTANCE_DEFAULT,
        )
        val open = PendingIntent.getActivity(
            ctx,
            213,
            Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val title = if (aiMissed) {
            text(ctx, "sa_ai_missed_title", "AI couldn't answer")
        } else {
            text(ctx, "sa_missed_title", "Missed call")
        }
        val b = NotificationCompat.Builder(ctx, channelId)
            .setSmallIcon(BageoStatusIcon.ALERT).setColor(BageoStatusIcon.accent(ctx)).addExtras(BageoStatusIcon.extras())
            .setContentTitle(title)
            .setContentText(number.ifBlank { text(ctx, "sa_call_unknown", "Unknown caller") })
            .setContentIntent(open)
            .setAutoCancel(true)
        if (number.isNotBlank()) {
            val dial = Intent().apply {
                setClassName(ctx, "com.pixelcallai.streamer.OwnerCallActivity")
                putExtra("mode", SCREEN_DIALER)
                putExtra("dial_number", number)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            }
            b.addAction(
                android.R.drawable.ic_menu_call,
                text(ctx, "sa_btn_callback", "Call back"),
                PendingIntent.getActivity(
                    ctx,
                    214,
                    dial,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
        }
        try {
            nm.notify(NOTIF_MISSED_ID, b.build())
        } catch (e: Exception) {
            Log.w(TAG, "missed-call notice failed: ${e.message}")
        }
    }
}
