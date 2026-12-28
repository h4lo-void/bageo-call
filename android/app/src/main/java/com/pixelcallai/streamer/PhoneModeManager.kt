// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.telecom.TelecomManager
import android.telephony.TelephonyManager
import android.util.Log
import java.io.File
import java.util.UUID
import java.util.concurrent.CopyOnWriteArraySet
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs

/**
 * The phone's two modes.
 *
 * - `ai`: the module's takeover. This app is the phone app and the call screener,
 *   Google Phone is disabled, Do Not Disturb is on and the ringer is at zero. The AI
 *   answers every call.
 * - `normal`: an ordinary phone. Google Phone is the phone app again, calls ring and
 *   the owner answers them. This app leaves every call alone; its service only keeps
 *   the connection to the agent so the phone can be switched back from the web console.
 *
 * The mode is stored in `/data/adb/pixelcallai/mode`, outside the module folder so it
 * survives module updates, and `service.sh` reads it at boot. No file = `ai`: that is
 * how every phone ran before this switch existed. [Prefs.phoneMode] mirrors it.
 *
 * The app needs no root for a switch. The module starts `mode_daemon.sh` as root at boot,
 * and it watches `files/mode/` in this app's device-protected storage: the app writes
 * `request` (one line, `<ai|normal> <id> [volumes]`), the helper takes it within two
 * seconds, runs the module's `apply_mode.sh` and writes `state` (key=value lines: the
 * mode, `pending`, `running`, the last request and its exit code, and the script's
 * `last_apply` as `log.*`). The script runs outside this app, so it finishes even when
 * Android stops the app on the way (losing the phone-app role can do that). It keeps
 * `pending` until every step worked; the next start of the service asks for the switch
 * again ([syncFromRoot]). A switch is refused during a call, and fails with
 * [ERR_NO_ROOT] when nobody takes the request (the module is not running).
 *
 * The app never guesses the mode: [Prefs.phoneMode], the muting and the listeners follow
 * the mode file as the script reports it, and only once the run has ended. While a switch
 * runs, or when no result comes in time, the app keeps the mode it had. A switch to the AI
 * phone that fails puts the phone back as a normal phone (the script undoes its steps),
 * and `heal_mode.sh` does the same at boot when a normal phone was left half switched.
 */
object PhoneModeManager {
    const val ERR_IN_CALL = "in_call"
    const val ERR_BUSY = "busy"
    const val ERR_INVALID_MODE = "invalid_mode"
    /** The module's helper did not take the request: the module is not running. */
    const val ERR_NO_ROOT = "no_root"
    const val ERR_SAVE = "save_failed"
    const val ERR_DIALER = "dialer_failed"
    const val ERR_SCREENING = "screening_failed"
    const val ERR_DND = "dnd_failed"
    const val ERR_VOLUME = "volume_failed"
    const val ERR_FAILED = "failed"

    /**
     * A switch to a normal phone that is done, but the ring volume did not come back (the
     * script's `warn=volume`): the owner is asked to turn it up.
     */
    const val WARN_VOLUME = "volume"

    /** Ids of switches started on the phone itself; their results are not sent to the agent. */
    const val LOCAL_ID_PREFIX = "app-"

    /** Key of the earpiece volume in the saved normal-phone volumes. */
    const val KEY_VOICE_CALL = "voice_call"

    /** Key of the ring volume in the saved normal-phone volumes. */
    const val KEY_RING = "ring"

    /**
     * [mode] is the phone's mode after the attempt; [error] is empty when [ok].
     * [dndMode]: with [ERR_DND], the name of the phone's mode that kept Do Not Disturb on
     * (as Settings > Modes shows it); empty when the script could not tell.
     * [warning]: a switch that is done but left something for the owner ([WARN_VOLUME]).
     */
    class Result(
        val ok: Boolean,
        val mode: String,
        val error: String,
        val dndMode: String = "",
        val warning: String = "",
    )

    /**
     * One run of the root script, read from `last_apply` ([dndMode] from `dnd_mode`,
     * [warning] from `warn`).
     */
    class ApplyLog(
        val id: String,
        val mode: String,
        val done: Boolean,
        val error: String,
        val dndMode: String = "",
        val warning: String = "",
    ) {
        val ok: Boolean get() = done && error.isEmpty()
    }

    fun interface Listener {
        /** The mode was (re)applied. Called on the switch thread. */
        fun onModeChanged(mode: String)
    }

    fun interface ResultListener {
        /** A switch ended, however it was started and however it ended. Called on the switch thread. */
        fun onSwitchResult(result: Result)
    }

    private const val TAG = "PhoneMode"
    /** Folder in device-protected storage that the module's mode_daemon.sh watches. */
    private const val DIR_NAME = "mode"
    private const val REQUEST_FILE = "request"
    private const val STATE_FILE = "state"
    /** Ring / notification / … volumes the phone had before it last became an AI phone. */
    private const val AUDIO_FILE = "normal_audio"
    /** apply_mode.sh's exit code when another run holds its lock. */
    private const val EXIT_LOCKED = 4
    /** The helper looks every 2 seconds: a request still there by then means it is not running. */
    private const val SCRIPT_START_MS = 10_000L
    private const val SCRIPT_MAX_MS = 90_000L
    private const val RETRY_DELAY_MS = 15_000L
    /** Look again soon after a call or a switch, until Bageo's Do Not Disturb can be released. */
    private const val SILENCE_RELEASE_DELAY_MS = 1_500L
    /** The module's helper starts about this long after boot at the latest. */
    internal const val BOOT_GRACE_MS = 180_000L
    private const val POLL_MS = 400L
    /**
     * Service start: how long to wait for a state written since this boot. At boot the
     * module starts its helper after this service (once the boot is complete).
     */
    internal const val SYNC_WAIT_MS = 300_000L
    private const val SYNC_POLL_MS = 2_000L
    /** The state's boot time and this app's may differ this much and still be one boot. */
    internal const val SAME_BOOT_SLACK_SEC = 30L

    private class Volume(val stream: Int, val key: String)

    /** Restored in normal mode, in the order of the script's arguments. */
    private val VOLUMES = listOf(
        Volume(AudioManager.STREAM_RING, KEY_RING),
        Volume(AudioManager.STREAM_NOTIFICATION, "notification"),
        Volume(AudioManager.STREAM_VOICE_CALL, KEY_VOICE_CALL),
        Volume(AudioManager.STREAM_MUSIC, "music"),
        Volume(AudioManager.STREAM_ALARM, "alarm"),
        Volume(AudioManager.STREAM_SYSTEM, "system"),
    )

    private val executor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "phone-mode").apply { isDaemon = true }
    }
    private val busy = AtomicBoolean(false)
    /** Standalone: a switch is held until the helper has reported since this boot. */
    private val bootHold = AtomicBoolean(false)
    /** Held while an owner switch is counted and queued, and while a held one is checked and sent. */
    private val holdLock = Any()
    /** Owner switches only. A silence-release re-apply does not move this. */
    private val ownerEpoch = java.util.concurrent.atomic.AtomicInteger(0)
    @Volatile
    private var heldEpoch = 0
    @Volatile
    private var heldTarget: String? = null
    /** The mode the running switch goes to; null when no switch runs. */
    @Volatile
    private var switchTarget: String? = null
    private val listeners = CopyOnWriteArraySet<Listener>()
    private val resultListeners = CopyOnWriteArraySet<ResultListener>()
    /** Standalone screen refresh when a boot hold starts or ends. Not a mode change. */
    private val holdListeners = CopyOnWriteArraySet<Runnable>()
    /** How the last switch in this process ended; null before the first one. */
    @Volatile
    private var lastResult: Result? = null
    private val mainHandler = Handler(Looper.getMainLooper())
    private var retryRunnable: Runnable? = null
    private var silenceReleaseRunnable: Runnable? = null

    private fun clearRetry() {
        retryRunnable?.let { mainHandler.removeCallbacks(it) }
        retryRunnable = null
    }

    private fun clearSilenceReleaseSchedule() {
        silenceReleaseRunnable?.let { mainHandler.removeCallbacks(it) }
        silenceReleaseRunnable = null
    }

    /**
     * "Do Not Disturb while AI answers" was turned off. The preference is already saved.
     * If a call is up or a switch is running, the module's Do Not Disturb stays until this
     * applies again; until then alerts must not treat it as the owner's.
     */
    fun onDailySoundEnabled(context: Context) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        if (!Prefs.isAiCallEnabled(ctx)) return
        Prefs.setSilenceReleasePending(ctx, true)
        if (silenceReleaseNeeded(true, dailySoundNow = true, couldNotApply = isSwitching() || !isPhoneIdle(ctx))) {
            scheduleSilenceRelease(ctx)
        }
    }

    /** Silence was turned back on: nothing is waiting to release Do Not Disturb. */
    fun onDailySoundDisabled(context: Context) {
        if (!BuildConfig.STANDALONE) return
        clearSilenceReleaseSchedule()
        Prefs.setSilenceReleasePending(context.applicationContext, false)
    }

    /**
     * Apply the daily-sound AI mode (the `app-nodnd-` request) once the phone is idle and
     * no switch is running, so Bageo's Do Not Disturb actually goes off. Waits and looks
     * again while a call or a switch is still in the way.
     */
    fun releaseSilenceIfPending(context: Context) {
        if (!BuildConfig.STANDALONE) return
        val ctx = context.applicationContext
        if (!Prefs.isSilenceReleasePending(ctx)) return
        if (!Prefs.isAiCallEnabled(ctx) || !Prefs.isStandaloneDailySound(ctx)) {
            Prefs.setSilenceReleasePending(ctx, false)
            return
        }
        if (isSwitching() || !isPhoneIdle(ctx)) {
            scheduleSilenceRelease(ctx)
            return
        }
        Log.i(TAG, "releasing Do Not Disturb left on by AI answering")
        // Not an owner choice: must not cancel a boot wait, and must not replace its target.
        requestSwitch(ctx, Prefs.PHONE_MODE_AI, callBusy = false, id = newModeRequestId(ctx), ownerChoice = false) {}
    }

    private fun scheduleSilenceRelease(ctx: Context) {
        val app = ctx.applicationContext
        clearSilenceReleaseSchedule()
        val task = Runnable {
            silenceReleaseRunnable = null
            releaseSilenceIfPending(app)
        }
        silenceReleaseRunnable = task
        mainHandler.postDelayed(task, SILENCE_RELEASE_DELAY_MS)
    }

    private fun scheduleRetry(ctx: Context, target: String) {
        clearRetry()
        val task = Runnable {
            retryRunnable = null
            if (!isPhoneIdle(ctx) || isSwitching()) return@Runnable
            Log.i(TAG, "retrying failed mode switch to $target")
            // Same id kind as the switch the owner started: Daily Sound keeps app-nodnd-.
            enqueueSwitch(ctx, target, callBusy = false, id = newModeRequestId(ctx), allowRetry = false) {}
        }
        retryRunnable = task
        mainHandler.postDelayed(task, RETRY_DELAY_MS)
    }

    fun addListener(listener: Listener) {
        listeners.add(listener)
    }

    fun removeListener(listener: Listener) {
        listeners.remove(listener)
    }

    fun addResultListener(listener: ResultListener) {
        resultListeners.add(listener)
    }

    fun removeResultListener(listener: ResultListener) {
        resultListeners.remove(listener)
    }

    fun addHoldListener(listener: Runnable) {
        holdListeners.add(listener)
    }

    fun removeHoldListener(listener: Runnable) {
        holdListeners.remove(listener)
    }

    private fun notifyHold() {
        for (listener in holdListeners) {
            try {
                listener.run()
            } catch (t: Throwable) {
                Log.e(TAG, "boot-hold listener failed", t)
            }
        }
    }

    /**
     * How the last switch ended (one the owner started, a retry, a start-up re-apply or one
     * the agent asked for), so a screen shows it even when it was not the one that asked or
     * was opened again since. Null before the first switch since the app started.
     */
    fun lastResult(): Result? = lastResult

    private fun publishResult(result: Result) {
        lastResult = result
        for (listener in resultListeners) {
            try {
                listener.onSwitchResult(result)
            } catch (t: Throwable) {
                Log.e(TAG, "switch result listener failed", t)
            }
        }
    }

    /** A switch (or the start-up check) is running. */
    fun isSwitching(): Boolean = busy.get()

    /** Standalone: a switch is held until the helper has reported since this boot. */
    fun isBootHolding(): Boolean = bootHold.get()

    /**
     * A switch to [mode] is running now. While the phone goes to a normal phone, the
     * app's copy of the mode still says AI until the script is done: nothing may mute
     * the phone or take the phone app role back then.
     */
    fun isSwitchingTo(mode: String): Boolean = switchTarget == mode

    /**
     * Whether the app may take the phone app and call screening roles (root commands)
     * right now: only an AI phone, never while this app switches to a normal phone, never
     * when the module reports a normal phone, and never while a switch this app is not
     * running itself (another instance of the app, say before Android restarted it) is
     * going. Checked again before each command, so one that was already on its way stops.
     */
    fun mayTakePhoneRoles(ctx: Context): Boolean {
        if (!Prefs.isAiCallEnabled(ctx) || isSwitchingTo(Prefs.PHONE_MODE_NORMAL)) return false
        val state = readRootState(ctx) ?: return true
        // A state from before this boot can still name the mode (the file survives reboots),
        // but its run flag means nothing.
        return decideTakeRoles(state.mode, state.running, isSwitchingTo(Prefs.PHONE_MODE_AI))
    }

    /**
     * The module's mode as its helper reports it since this boot, with no run going; null
     * when unknown (no state yet, written before this boot, or a run is going). Cheap: one
     * small file read, usable from any process.
     */
    fun settledModuleMode(ctx: Context): String? =
        readRootState(ctx)?.takeIf { it.current && !it.running && !it.pending }?.mode

    fun isValidMode(mode: String): Boolean =
        mode == Prefs.PHONE_MODE_AI || mode == Prefs.PHONE_MODE_NORMAL

    fun newLocalId(): String = LOCAL_ID_PREFIX + UUID.randomUUID()

    /** Standalone Daily Sound switches use `app-nodnd-` so apply_mode.sh skips global DND and notification muting. */
    fun newModeRequestId(context: Context): String =
        retryModeRequestId(BuildConfig.STANDALONE && Prefs.isStandaloneDailySound(context))

    /** The id goes into the request line: letters, digits and dashes only. */
    fun safeId(id: String): String =
        id.filter { (it.isLetterOrDigit() && it.code < 128) || it == '-' }.take(64)

    /**
     * Switch to [target] in the background. [callBusy] = the caller knows a call is
     * ringing or active. [onDone] runs on the switch thread, or right away when the
     * switch cannot start.
     */
    fun requestSwitch(
        context: Context,
        target: String,
        callBusy: Boolean,
        id: String = newModeRequestId(context),
        ownerChoice: Boolean = true,
        onDone: (Result) -> Unit,
    ) {
        val dropped = synchronized(holdLock) {
            ownerEpoch.set(nextOwnerEpoch(ownerEpoch.get(), ownerChoice))
            val released = ownerChoice && releaseHold()
            clearRetry()
            enqueueSwitch(context, target, callBusy, id, allowRetry = true, onDone = onDone)
            released
        }
        if (dropped) notifyHold()
    }

    /**
     * Standalone and its Quick Settings tile. While the helper has not reported since this
     * boot, holds until [SYNC_WAIT_MS] from boot, then runs the normal switch. A missing
     * module does not hold: that goes straight to [requestSwitch], as before. True when the
     * caller should show the boot wait. The computer edition keeps [requestSwitch].
     */
    fun requestSwitchAfterBoot(
        context: Context,
        target: String,
        callBusy: Boolean,
        id: String = newModeRequestId(context),
        onDone: (Result) -> Unit,
    ): Boolean {
        val ctx = context.applicationContext
        if (bootReadiness(ctx) != BootReadiness.WAIT) {
            requestSwitch(ctx, target, callBusy, id, onDone = onDone)
            return false
        }
        val epoch = synchronized(holdLock) {
            clearRetry()
            nextOwnerEpoch(ownerEpoch.get(), ownerChoice = true).also {
                ownerEpoch.set(it)
                heldEpoch = it
                heldTarget = target
                bootHold.set(true)
            }
        }
        Thread({
            finishBootHold(ctx, target, id, epoch, onDone)
        }, "phone-mode-boot").apply { isDaemon = true }.start()
        return true
    }

    /** Still inside the boot window [syncFromRoot] already waits. */
    fun withinBootWindow(): Boolean = SystemClock.elapsedRealtime() < SYNC_WAIT_MS

    /**
     * After a switch to AI, the phone-app role may still be settling. Holds the same way
     * until this app is the default phone app, or the boot window ends. Does not run the
     * role commands again and does not undo a switch.
     */
    fun watchDialerAfterBoot(context: Context, onSettled: (Boolean) -> Unit) {
        val ctx = context.applicationContext
        if (dialerWatchNow(ctx) != DialerWatch.WAIT) {
            onSettled(true)
            return
        }
        if (!bootHold.compareAndSet(false, true)) {
            onSettled(false)
            return
        }
        val epoch = heldEpoch
        Thread({
            var errored = false
            try {
                when (awaitDialer(ctx)) {
                    DialerWatch.DONE, DialerWatch.STOP -> Unit
                    DialerWatch.WAIT -> {
                        // Window ended and the phone is still an AI phone: the existing dialer failure.
                        if (dialerWatchNow(ctx) == DialerWatch.WAIT) {
                            publishResult(Result(false, Prefs.phoneMode(ctx), ERR_DIALER))
                            errored = true
                        }
                    }
                }
            } finally {
                if (heldEpoch == epoch) bootHold.set(false)
            }
            try {
                onSettled(!errored)
            } catch (t: Throwable) {
                Log.e(TAG, "dialer watch callback failed", t)
            }
        }, "phone-mode-dialer").apply { isDaemon = true }.start()
    }

    private fun finishBootHold(
        ctx: Context,
        target: String,
        id: String,
        epoch: Int,
        onDone: (Result) -> Unit,
    ) {
        try {
            // A call that started on the way waits out, up to the same limit.
            var tryId = id
            while (waitUntilBootSettled(ctx, epoch) != BootPoll.DROPPED && waitOutCall(ctx, epoch)) {
                if (sendHeld(ctx, target, tryId, epoch, onDone) == HeldSend.OVER) return
                // A new id: the helper's last answer is not taken for this try's.
                tryId = retryModeRequestId(isNoDndId(id))
                pause(SYNC_POLL_MS)
            }
            dropHold(epoch)
        } catch (t: Throwable) {
            Log.e(TAG, "boot hold failed", t)
            if (stillHeld(epoch)) {
                dropHold(epoch)
                val failed = Result(false, Prefs.phoneMode(ctx), ERR_FAILED)
                publishResult(failed)
                try {
                    onDone(failed)
                } catch (_: Throwable) {
                }
            }
        }
    }

    /**
     * The ordinary switch, unless a newer owner switch has taken over. A state file left by
     * the boot before can look like this boot's with its clock off, so a request nobody took
     * yet keeps the wait and is sent [HeldSend.AGAIN]; at the limit its result stands.
     */
    private fun sendHeld(
        ctx: Context,
        target: String,
        id: String,
        epoch: Int,
        onDone: (Result) -> Unit,
    ): HeldSend {
        val actual = readRootState(ctx)?.takeIf { it.current }?.mode
        if (actual != null && decideBootResume(target, actual) == BootResume.RESTORE &&
            dialerWatchNow(ctx) != DialerWatch.WAIT && stillHeld(epoch)
        ) {
            if (Prefs.phoneMode(ctx) != actual) adoptModeLight(ctx, actual)
            dropHold(epoch)
            val done = Result(true, Prefs.phoneMode(ctx), "")
            publishResult(done)
            onDone(done)
            return HeldSend.OVER
        }
        val start = SystemClock.elapsedRealtime()
        while (stillHeld(epoch) && isSwitching() && SystemClock.elapsedRealtime() - start < SCRIPT_MAX_MS) {
            if (!pause(SYNC_POLL_MS)) break
        }
        val ended = CountDownLatch(1)
        val again = AtomicBoolean(false)
        val sent = synchronized(holdLock) {
            if (!stillHeld(epoch)) {
                false
            } else {
                clearRetry()
                enqueueSwitch(ctx, target, callBusy = false, id = id, allowRetry = true, absorb = { result ->
                    val next = afterHeldSwitch(result.ok, result.error, stillHeld(epoch), withinBootWindow())
                    if (next == HeldResult.SHOW) dropHold(epoch) else clearRetry()
                    again.set(next == HeldResult.AGAIN)
                    ended.countDown()
                    next != HeldResult.SHOW
                }, onDone = onDone)
                true
            }
        }
        if (!sent || !ended.await(SCRIPT_START_MS + 2 * SCRIPT_MAX_MS, TimeUnit.MILLISECONDS)) {
            dropHold(epoch)
            return HeldSend.OVER
        }
        return if (again.get()) HeldSend.AGAIN else HeldSend.OVER
    }

    /** The held target is still the owner's last word. */
    private fun stillHeld(epoch: Int): Boolean = bootHold.get() && heldTarget != null && heldEpoch == epoch &&
        heldSwitchAfter(epoch, ownerEpoch.get()) == HeldSwitch.KEEP

    /** With [holdLock] held. True when something was held. */
    private fun releaseHold(): Boolean {
        heldTarget = null
        return bootHold.getAndSet(false)
    }

    private fun dropHold(epoch: Int) {
        val released = synchronized(holdLock) { heldEpoch == epoch && releaseHold() }
        if (released) notifyHold()
    }

    /** This boot's file whose wall clock is off by more than [SAME_BOOT_SLACK_SEC]. */
    private fun skewedThisBoot(state: RootState?): Boolean {
        if (state == null || state.current) return false
        val elapsedSec = SystemClock.elapsedRealtime() / 1000
        val bootSec = (System.currentTimeMillis() - SystemClock.elapsedRealtime()) / 1000
        return stateUptimeFitsThisBoot(state.uptimeSec, elapsedSec, SAME_BOOT_SLACK_SEC) &&
            !stateLooksCurrent(state.updatedSec, state.uptimeSec, bootSec, SAME_BOOT_SLACK_SEC)
    }

    private fun bootReadiness(ctx: Context): BootReadiness {
        val state = readRootState(ctx)
        return decideBootReadiness(
            hasCurrentState = state?.current == true,
            moduleOk = AnswerReadiness.moduleOk(ctx),
            elapsedMs = SystemClock.elapsedRealtime(),
            waitLimitMs = SYNC_WAIT_MS,
        )
    }

    private fun waitUntilBootSettled(ctx: Context, epoch: Int): BootPoll {
        while (stillHeld(epoch)) {
            val state = readRootState(ctx)
            if (state?.current == true || skewedThisBoot(state)) return BootPoll.READY
            val left = SYNC_WAIT_MS - SystemClock.elapsedRealtime()
            if (left <= 0) return BootPoll.TIMEOUT
            if (!pause(minOf(SYNC_POLL_MS, left))) return if (stillHeld(epoch)) BootPoll.TIMEOUT else BootPoll.DROPPED
        }
        return BootPoll.DROPPED
    }

    /** A call that starts during the wait is not an immediate in-call failure. Same boot limit. */
    private fun waitOutCall(ctx: Context, epoch: Int): Boolean {
        while (stillHeld(epoch)) {
            when (decideCallDuringBootWait(!isPhoneIdle(ctx), SystemClock.elapsedRealtime(), SYNC_WAIT_MS)) {
                BootCall.KEEP_WAITING -> {
                    val left = SYNC_WAIT_MS - SystemClock.elapsedRealtime()
                    if (left <= 0) return stillHeld(epoch)
                    if (!pause(minOf(SYNC_POLL_MS, left))) return stillHeld(epoch)
                }
                BootCall.SEND -> return stillHeld(epoch)
            }
        }
        return false
    }

    private fun dialerWatchNow(ctx: Context): DialerWatch = decideDialerWatch(
        isDefault = DialerRoleHelper.isDefaultDialer(ctx),
        aiEnabled = Prefs.isAiCallEnabled(ctx),
        switchingToNormal = isSwitchingTo(Prefs.PHONE_MODE_NORMAL),
    )

    /** Poll until the role settles, the owner left AI mode, or the boot window ends. No role commands. */
    private fun awaitDialer(ctx: Context): DialerWatch {
        while (true) {
            when (val now = dialerWatchNow(ctx)) {
                DialerWatch.DONE, DialerWatch.STOP -> return now
                DialerWatch.WAIT -> {
                    val left = SYNC_WAIT_MS - SystemClock.elapsedRealtime()
                    if (left <= 0) return dialerWatchNow(ctx)
                    if (!pause(minOf(SYNC_POLL_MS, left))) return dialerWatchNow(ctx)
                }
            }
        }
    }

    private fun enqueueSwitch(
        context: Context,
        target: String,
        callBusy: Boolean,
        id: String,
        allowRetry: Boolean,
        absorb: (Result) -> Boolean = { false },
        onDone: (Result) -> Unit,
    ) {
        val ctx = context.applicationContext
        val current = Prefs.phoneMode(ctx)
        val runId = safeId(id).ifEmpty { newLocalId() }
        val refused = when {
            !isValidMode(target) -> ERR_INVALID_MODE
            callBusy || !isPhoneIdle(ctx) -> ERR_IN_CALL
            !busy.compareAndSet(false, true) -> ERR_BUSY
            else -> null
        }
        if (refused != null) {
            Log.i(TAG, "switch to $target refused: $refused")
            val result = Result(false, current, refused)
            if (absorb(result)) return
            if (BuildConfig.STANDALONE && target == Prefs.PHONE_MODE_AI &&
                (refused == ERR_IN_CALL || refused == ERR_BUSY) &&
                (isNoDndId(runId) || Prefs.isStandaloneDailySound(ctx))
            ) {
                Prefs.setSilenceReleasePending(ctx, true)
                scheduleSilenceRelease(ctx)
            }
            publishResult(result)
            onDone(result)
            return
        }
        executor.execute {
            val result = try {
                switchBlocking(ctx, target, runId, allowRetry)
            } catch (t: Throwable) {
                Log.e(TAG, "switch to $target crashed", t)
                Result(false, Prefs.phoneMode(ctx), ERR_FAILED)
            } finally {
                busy.set(false)
            }
            if (absorb(result)) return@execute
            finishSilenceRelease(ctx, target, runId, result)
            Log.i(
                TAG,
                "switch to $target id=$runId ok=${result.ok} mode=${result.mode} error=${result.error} warning=${result.warning}",
            )
            publishResult(result)
            try {
                onDone(result)
            } catch (t: Throwable) {
                Log.e(TAG, "switch callback failed", t)
            }
        }
    }

    /**
     * Service start: bring the phone in line with the module's mode file. Runs the
     * switch again when the last one did not finish (`pending`), when the mode is
     * normal but Bageo is still the phone app (an interrupted switch, or an older
     * version that took the phone over again), or when the app's copy of the mode is
     * different. [onUnreported] gets the result of a switch the agent asked for whose
     * answer was never sent (the app was stopped while it ran).
     *
     * At boot this service starts before the module's helper, and the state file can
     * still be the one from before the reboot, so this first waits (on its own thread)
     * for a state written since this boot. A Do Not Disturb release still waiting
     * ([releaseSilenceIfPending]) is asked for here too: its timer does not outlive the app.
     */
    fun syncFromRoot(context: Context, onUnreported: (ApplyLog) -> Unit) {
        val ctx = context.applicationContext
        appDir(ctx)
        Thread({
            val reported = waitForCurrentState(ctx)
            if (!reported) Log.w(TAG, "start-up check skipped: no state from the Bageo module since boot")
            startUpCheck(
                moduleReported = reported,
                claim = { busy.compareAndSet(false, true) },
                execute = { run -> executor.execute { run() } },
                check = {
                    val reapplied = try {
                        syncBlocking(ctx, onUnreported)
                    } catch (t: Throwable) {
                        Log.e(TAG, "start-up check failed", t)
                        null
                    } finally {
                        busy.set(false)
                    }
                    reapplied?.let(::publishResult)
                },
                releaseSilence = { mainHandler.post { releaseSilenceIfPending(ctx) } },
            )
        }, "phone-mode-sync").apply { isDaemon = true }.start()
    }

    /** What the module's helper last reported (`state`). */
    private class RootState(
        val mode: String,
        val pending: Boolean,
        /** A run is going; never true for a state written before this boot. */
        val running: Boolean,
        /** Written since this boot. */
        val current: Boolean,
        /** The last request the helper took, and the script's exit code once that run ended. */
        val request: String,
        val exit: Int?,
        val error: String,
        val log: ApplyLog?,
        val updatedSec: Long? = null,
        val uptimeSec: Long? = null,
    )

    /** The start-up check; the result of the switch it ran again, or null when it ran none. */
    private fun syncBlocking(ctx: Context, onUnreported: (ApplyLog) -> Unit): Result? {
        var state = readRootState(ctx) ?: return null
        if (state.running) {
            // A run started before the app was stopped: let it finish.
            if (state.request.isNotEmpty()) waitForRun(ctx, state.request)
            state = readRootState(ctx) ?: return null
        }
        var reapplied: Result? = null
        val unreported = state.log?.takeIf {
            it.done && !it.id.startsWith(LOCAL_ID_PREFIX) && it.id != "invalid" &&
                it.id != Prefs.reportedApplyId(ctx)
        }
        val mirror = Prefs.phoneMode(ctx)
        val why = when {
            state.pending -> "the last switch did not finish"
            state.mode == Prefs.PHONE_MODE_NORMAL && defaultDialer(ctx) == ctx.packageName ->
                "normal mode, but Bageo is still the phone app"
            state.mode == Prefs.PHONE_MODE_AI && defaultDialer(ctx).let { it.isNotEmpty() && it != ctx.packageName } ->
                "AI mode, but Bageo is not the phone app"
            state.mode != mirror -> "the module file says ${state.mode}, the app had $mirror"
            else -> null
        }
        if (why == null) {
            Log.i(TAG, "start-up check: ${state.mode}, nothing to do")
            // A failed switch whose end the app did not see leaves the record behind.
            if (!state.pending) forgetOwnerQuiet(ctx, state.mode)
        } else if (!isPhoneIdle(ctx)) {
            Log.w(TAG, "start-up check: $why; a call is on, try again at the next start")
        } else {
            Log.i(TAG, "start-up check: $why; applying ${state.mode} again")
            val id = newModeRequestId(ctx)
            val r = switchBlocking(ctx, state.mode, id)
            if (r.ok) adoptMode(ctx, r.mode)
            finishSilenceRelease(ctx, state.mode, id, r)
            Log.i(TAG, "start-up re-apply ok=${r.ok} error=${r.error} warning=${r.warning}")
            reapplied = r
        }
        unreported?.let(onUnreported)
        return reapplied
    }

    /**
     * False while a call rings or is active. TelephonyManager can stay IDLE during a Wi-Fi
     * call or a call on the second SIM (eSIM), so Telecom's view (every SIM, Wi-Fi calling)
     * and Bageo's own (its in-call service, the AI's call) count too; a switch then would
     * cut the AI off in the middle of the call ([decidePhoneIdle]).
     */
    @Suppress("DEPRECATION")
    fun isPhoneIdle(ctx: Context): Boolean {
        val state = try {
            ctx.getSystemService(TelephonyManager::class.java)?.callState
        } catch (_: Exception) {
            null
        }
        val telecomInCall = try {
            ctx.getSystemService(TelecomManager::class.java)?.isInManagedCall
        } catch (_: Exception) {
            null
        }
        val audioMode = try {
            ctx.getSystemService(AudioManager::class.java)?.mode
        } catch (_: Exception) {
            null
        }
        val bageoSeesCall = SilentInCallService.hasLiveCalls() || CallAudioService.isLiveAiCallActive()
        return decidePhoneIdle(state, telecomInCall, bageoSeesCall, audioMode)
    }

    /** The default phone app's package; empty when unknown. */
    private fun defaultDialer(ctx: Context): String = try {
        ctx.getSystemService(TelecomManager::class.java)?.defaultDialerPackage.orEmpty()
    } catch (_: Exception) {
        ""
    }

    /**
     * Fast non-blocking reconciliation of [Prefs.phoneMode] against `files/mode/state`
     * written by `mode_daemon.sh`. Ensures that if Android stopped Bageo's process
     * mid-switch when `ROLE_DIALER` moved back to Google Phone, the next UI/tile/receiver
     * read immediately sees the completed root mode (`normal` or `ai`).
     */
    fun reconcileLocalMirror(context: Context): String {
        if (BuildConfig.STANDALONE) return reconcileStandalone(context, "start")
        val ctx = context.applicationContext
        val state = readRootState(ctx)
        if (state != null && state.current && !state.running && !state.pending) {
            val current = Prefs.phoneMode(ctx)
            if (state.mode != current) {
                Log.i(TAG, "reconcileLocalMirror: updating app mode $current -> ${state.mode}")
                adoptMode(ctx, state.mode)
            }
        }
        return Prefs.phoneMode(ctx)
    }

    /**
     * Standalone: a quick look (two small reads, no root, no script) at whether the app's
     * mode still matches the phone, made when the app's process starts, when the call
     * service is started and when a call rings. It compares the module's mode as its
     * helper last reported it (`state`, settled since this boot) and which app holds the
     * phone app role: an AI phone has Bageo as the phone app, so the module's AI wins when
     * Bageo is (or may be) the phone app, and the module's normal always wins. A phone
     * switched behind the app's back (the root script run by hand) then follows at once,
     * so a call does not ring unseen while the app thinks it is a normal phone.
     * [bageoIsPhoneApp]: known by the caller (a call reached Bageo's in-call service), or
     * null to ask Android. Never during a switch or while a call rings for the owner.
     */
    fun reconcileStandalone(context: Context, where: String, bageoIsPhoneApp: Boolean? = null): String {
        val ctx = context.applicationContext
        val app = Prefs.phoneMode(ctx)
        val state = readRootState(ctx)
        val settled = state?.takeIf { it.current && !it.running && !it.pending }?.mode
        val role = bageoIsPhoneApp ?: defaultDialer(ctx).takeIf { it.isNotEmpty() }?.let { it == ctx.packageName }
        val fix = decideModeFix(app, settled, role, busy = isSwitching() || OwnerRing.isHandedToOwner())
        val mode = when (fix) {
            ModeFix.ADOPT_AI -> Prefs.PHONE_MODE_AI
            ModeFix.ADOPT_NORMAL -> Prefs.PHONE_MODE_NORMAL
            ModeFix.KEEP -> null
        }
        if (mode != null) {
            Log.w(TAG, "mode check ($where): module $settled, Bageo phone app=$role, app had $app; app now $mode")
            adoptModeLight(ctx, mode)
        } else if ((settled != null && settled != app) || (app == Prefs.PHONE_MODE_NORMAL && role == true)) {
            Log.w(TAG, "mode check ($where): module ${settled ?: "unknown"}, Bageo phone app=$role, app $app; kept")
        }
        return Prefs.phoneMode(ctx)
    }

    /**
     * The app's copy of the mode becomes [mode] without running the module's script (the
     * phone already is that). Nothing here blocks: an AI phone gets its call service
     * started, and the listeners and the microphone are handled on a thread of their own.
     */
    private fun adoptModeLight(ctx: Context, mode: String) {
        if (!Prefs.setPhoneMode(ctx, mode)) {
            Log.w(TAG, "mode check: cannot save $mode")
            return
        }
        if (mode == Prefs.PHONE_MODE_NORMAL) {
            LocalAudioGuard(ctx).release()
            forgetOwnerQuiet(ctx, mode)
        } else {
            CallAudioService.ensureArmed(ctx)
        }
        Thread({
            if (mode == Prefs.PHONE_MODE_NORMAL) unmuteMicrophone(ctx)
            notifyListeners(mode)
        }, "phone-mode-check").apply { isDaemon = true }.start()
    }

    /**
     * Launch the phone's real system Phone / Dialer app (e.g. Google Phone) in normal mode,
     * optionally prefilling [number]. Never launches Bageo itself.
     */
    fun openSystemPhoneApp(context: Context, number: String = ""): Boolean {
        val ctx = context.applicationContext
        val pm = ctx.packageManager
        val candidates = linkedSetOf<String>()
        val def = defaultDialer(ctx)
        if (def.isNotBlank() && def != ctx.packageName) {
            candidates.add(def)
        }
        candidates.add("com.google.android.dialer")
        try {
            val query = pm.queryIntentActivities(Intent(Intent.ACTION_DIAL, Uri.parse("tel:")), 0)
            for (ri in query) {
                val pkg = ri.activityInfo?.packageName.orEmpty()
                if (pkg.isNotBlank() && pkg != ctx.packageName) candidates.add(pkg)
            }
        } catch (_: Exception) {
        }

        val cleanNum = number.trim()
        for (pkg in candidates) {
            if (cleanNum.isNotEmpty()) {
                val dialIntent = Intent(Intent.ACTION_DIAL, Uri.fromParts("tel", cleanNum, null))
                    .setPackage(pkg)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                try {
                    ctx.startActivity(dialIntent)
                    return true
                } catch (_: Exception) {
                }
            }
            val launchIntent = try {
                pm.getLaunchIntentForPackage(pkg)?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            } catch (_: Exception) {
                null
            }
            if (launchIntent != null) {
                try {
                    ctx.startActivity(launchIntent)
                    return true
                } catch (_: Exception) {
                }
            }
            val bareDial = Intent(Intent.ACTION_DIAL)
                .setPackage(pkg)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            try {
                ctx.startActivity(bareDial)
                return true
            } catch (_: Exception) {
            }
        }
        return false
    }

    /** The module's mode file (no file = ai) as the helper last reported it; null without a state. */
    private fun readRootMode(ctx: Context): String? = readRootState(ctx)?.mode

    private fun switchBlocking(ctx: Context, target: String, id: String, allowRetry: Boolean = false): Result {
        switchTarget = target
        try {
            val result = switchBlockingInner(ctx, target, id, allowRetry)
            // A switch to the AI that failed can leave the record it saved on the way. A run
            // still going may yet succeed: [followLateFinish] looks then.
            if (target == Prefs.PHONE_MODE_AI && !result.ok) forgetOwnerQuiet(ctx, result.mode, scriptRunning(ctx))
            return result
        } finally {
            switchTarget = null
        }
    }

    private fun switchBlockingInner(ctx: Context, target: String, id: String, allowRetry: Boolean): Result {
        val before = Prefs.phoneMode(ctx)
        if (!isPhoneIdle(ctx)) return Result(false, before, ERR_IN_CALL)
        if (scriptRunning(ctx)) return Result(false, before, ERR_BUSY)
        if (target == Prefs.PHONE_MODE_AI && before == Prefs.PHONE_MODE_NORMAL) {
            saveNormalVolumes(ctx)
            saveOwnerQuietIfOwners(ctx)
        }
        val noDnd = isNoDndId(id)
        // A switch to AI in Daily Sound gets them too: when the phone leaves the silent AI
        // mode for Daily Sound, the script turns the ring and notification volumes back on.
        val volumes = if (target == Prefs.PHONE_MODE_NORMAL || noDnd) normalVolumes(ctx, noDnd) else emptyList()
        // Android 15+: turn Bageo's own Do Not Disturb mode off now, before the script checks
        // that Do Not Disturb went off (the audio guard's release below is only queued).
        if (target == Prefs.PHONE_MODE_NORMAL) {
            LocalAudioGuard.turnOffOwnDndMode(ctx)
            // Role commands already on their way (each up to 5 s) end before the script runs.
            DialerRoleHelper.waitForRoleCommands()
        }
        val request = File(appDir(ctx), REQUEST_FILE)
        val line = (listOf(target, id) + volumes.map { it.toString() }).joinToString(" ")
        if (!writeRequest(request, line)) return Result(false, before, ERR_FAILED)
        if (!waitForPickup(request)) {
            // Right after a boot the module's helper starts late (boot completed + ~10 s):
            // "busy, try again" then, not "the module is not running".
            val early = SystemClock.elapsedRealtime() < BOOT_GRACE_MS
            Log.e(TAG, "nobody took the mode request (id=$id, early=$early)")
            return Result(false, before, if (early) ERR_BUSY else ERR_NO_ROOT)
        }
        val log = waitForRun(ctx, id)
        if (log == null) {
            // No result in time: the script may still be running. Keep the mode the app
            // had, and follow the mode file once the script has ended.
            followLateFinish(ctx, target, id, before)
            return resolveOutcome(target, before, null, null)
        }
        // The mode file is the truth (a failed switch puts the old mode back).
        val result = resolveOutcome(target, before, log, readRootMode(ctx))
        adoptMode(ctx, result.mode)
        if (!result.ok) {
            // Do Not Disturb that will not go off stays on until the owner turns that mode
            // off, and every try first puts the phone back in AI mode: no automatic retry.
            if (allowRetry && log.error != ERR_DND) scheduleRetry(ctx, target)
            return result
        }
        clearRetry()
        Prefs.clearLegacyAiSwitch(ctx)
        if (result.warning == WARN_VOLUME && result.mode == Prefs.PHONE_MODE_NORMAL &&
            ringBackByApp(ctx, volumes)
        ) {
            Log.i(TAG, "the ring volume the script could not bring back was set by the app")
            return Result(true, result.mode, "")
        }
        return result
    }

    /**
     * Last try after the script's `warn=volume`: the ringer and the ring and notification
     * volumes ([volumes] as passed to the script) set through Android's own audio API. True
     * when the phone now rings. Android may refuse some of it; that only keeps the warning.
     */
    private fun ringBackByApp(ctx: Context, volumes: List<Int>): Boolean {
        val am = ctx.getSystemService(AudioManager::class.java) ?: return false
        try {
            if (am.ringerMode != AudioManager.RINGER_MODE_NORMAL) am.ringerMode = AudioManager.RINGER_MODE_NORMAL
        } catch (e: Exception) {
            Log.w(TAG, "ringer mode: ${e.message}")
        }
        for ((i, v) in VOLUMES.take(2).withIndex()) {
            val index = volumes.getOrNull(i) ?: continue
            if (index <= 0) continue
            try {
                am.setStreamVolume(v.stream, index, 0)
            } catch (e: Exception) {
                Log.w(TAG, "${v.key} volume: ${e.message}")
            }
        }
        return (streamVolume(am, AudioManager.STREAM_RING) ?: 0) > 0 &&
            am.ringerMode == AudioManager.RINGER_MODE_NORMAL
    }

    /**
     * The app's copy of the mode becomes [mode], the one the module's file has. In normal
     * mode muting stops too (the script has changed the system settings by now).
     */
    private fun adoptMode(ctx: Context, mode: String) {
        Prefs.setPhoneMode(ctx, mode)
        if (mode == Prefs.PHONE_MODE_NORMAL) {
            LocalAudioGuard(ctx).release()
            unmuteMicrophone(ctx)
            forgetOwnerQuiet(ctx, mode)
        } else if (mode == Prefs.PHONE_MODE_AI) {
            DialerRoleHelper.ensureRoles(ctx)
            CallAudioService.ensureArmed(ctx)
        }
        notifyListeners(mode)
    }

    /**
     * The owner's ringer record from before AI answering, and a Do Not Disturb release still
     * waiting, are over once the phone is a normal phone ([ownerQuietOver]).
     */
    private fun forgetOwnerQuiet(ctx: Context, mode: String, runGoing: Boolean = false) {
        if (!BuildConfig.STANDALONE || !ownerQuietOver(mode, runGoing)) return
        Prefs.clearOwnerBeforeQuiet(ctx)
        Prefs.setSilenceReleasePending(ctx, false)
    }

    /**
     * After a switch to [target] (run [id], the app had [before]) timed out: once the helper
     * reports no run, take over the mode file's mode if it differs from the app's copy (a
     * switch the app started again, or the next start-up check, does that itself), and
     * replace the "did not finish" result with how the run really ended.
     */
    private fun followLateFinish(ctx: Context, target: String, id: String, before: String) {
        Thread({ followLateFinishBlocking(ctx, target, id, before) }, "phone-mode-follow")
            .apply { isDaemon = true }.start()
    }

    private fun followLateFinishBlocking(ctx: Context, target: String, id: String, before: String) {
        val start = SystemClock.elapsedRealtime()
        while (SystemClock.elapsedRealtime() - start < SCRIPT_MAX_MS) {
            if (!pause(SYNC_POLL_MS) || busy.get()) return
            val state = readRootState(ctx)
            if (state == null || !state.current || state.running) continue
            if (state.mode != Prefs.phoneMode(ctx)) {
                Log.i(TAG, "late finish: the module's mode file says ${state.mode}")
                adoptMode(ctx, state.mode)
            }
            if (!busy.get()) forgetOwnerQuiet(ctx, state.mode)
            if (!busy.get()) publishResult(lateOutcome(target, before, state.log?.takeIf { it.id == id }, state.mode))
            return
        }
    }

    private fun notifyListeners(mode: String) {
        for (listener in listeners) {
            try {
                listener.onModeChanged(mode)
            } catch (t: Throwable) {
                Log.e(TAG, "mode listener failed", t)
            }
        }
    }

    // ------------------------------------------------------------- the module's helper

    /** `files/mode/` in device-protected storage (usable before the first unlock); made when missing. */
    private fun appDir(ctx: Context): File {
        val dir = File(ctx.createDeviceProtectedStorageContext().filesDir, DIR_NAME)
        if (!dir.isDirectory && !dir.mkdirs()) Log.w(TAG, "cannot create $dir")
        return dir
    }

    /** Written to a temporary file and renamed, so the helper never reads half a request. */
    private fun writeRequest(request: File, line: String): Boolean {
        val tmp = File(request.parentFile, "$REQUEST_FILE.tmp")
        return try {
            tmp.writeText(line + "\n")
            if (tmp.renameTo(request)) {
                true
            } else {
                Log.e(TAG, "cannot hand the mode request over")
                tmp.delete()
                false
            }
        } catch (e: Exception) {
            Log.e(TAG, "cannot write the mode request", e)
            tmp.delete()
            false
        }
    }

    /**
     * True once the helper took [request] (it renames the file). Still there after
     * [SCRIPT_START_MS]: withdrawn, false. A failed delete means it was taken just then.
     */
    private fun waitForPickup(request: File): Boolean {
        val start = SystemClock.elapsedRealtime()
        while (request.exists()) {
            if (SystemClock.elapsedRealtime() - start > SCRIPT_START_MS || !pause(POLL_MS)) {
                return !request.delete()
            }
        }
        return true
    }

    /**
     * The script's log for request [id] once the helper is done with it. A run that ended
     * without one stopped before its first step ([EXIT_LOCKED]: another run held the lock).
     * Null when nothing came back in time.
     */
    private fun waitForRun(ctx: Context, id: String): ApplyLog? {
        val start = SystemClock.elapsedRealtime()
        while (true) {
            val state = readRootState(ctx)
            val log = state?.log
            if (log != null && log.id == id && log.done) return log
            if (state != null && state.request == id && state.exit != null) {
                Log.e(TAG, "the mode script ended without a result (id=$id exit=${state.exit} ${state.error})")
                return ApplyLog(id, "", true, if (state.exit == EXIT_LOCKED) ERR_BUSY else ERR_FAILED)
            }
            if (SystemClock.elapsedRealtime() - start > SCRIPT_MAX_MS) {
                Log.e(TAG, "the mode script did not finish in time (id=$id)")
                return null
            }
            if (!pause(POLL_MS)) return null
        }
    }

    /** Poll until the helper has written a state since this boot; false after [SYNC_WAIT_MS]. */
    private fun waitForCurrentState(ctx: Context): Boolean {
        val start = SystemClock.elapsedRealtime()
        while (true) {
            if (readRootState(ctx)?.current == true) return true
            if (SystemClock.elapsedRealtime() - start > SYNC_WAIT_MS || !pause(SYNC_POLL_MS)) return false
        }
    }

    private fun scriptRunning(ctx: Context): Boolean = readRootState(ctx)?.running == true

    /** The helper's `state` file; null when there is none (the module has not run yet). */
    private fun readRootState(ctx: Context): RootState? {
        val text = try {
            val file = File(appDir(ctx), STATE_FILE)
            if (!file.isFile) return null
            file.readText()
        } catch (e: Exception) {
            Log.w(TAG, "cannot read the mode state: ${e.message}")
            return null
        }
        val kv = keyValues(text)
        if (kv["daemon"] != "1") return null
        val log = parseLog(
            kv.filterKeys { it.startsWith("log.") }.mapKeys { it.key.removePrefix("log.") },
        )
        // Same boot: the boot time the state implies matches this app's.
        val updated = kv["updated"]?.toLongOrNull()
        val uptime = kv["uptime"]?.toLongOrNull()
        val bootSec = (System.currentTimeMillis() - SystemClock.elapsedRealtime()) / 1000
        val current = updated != null && uptime != null &&
            abs(updated - uptime - bootSec) <= SAME_BOOT_SLACK_SEC
        return RootState(
            mode = Prefs.normalizeMode(kv["mode"].orEmpty()),
            pending = kv["pending"] == "1",
            running = current && kv["running"] == "1",
            current = current,
            request = kv["request"].orEmpty(),
            exit = kv["exit"]?.toIntOrNull(),
            error = kv["error"].orEmpty(),
            log = log,
            updatedSec = updated,
            uptimeSec = uptime,
        )
    }

    /** `key=value` lines; the first `=` splits. */
    private fun keyValues(text: String): Map<String, String> {
        val map = mutableMapOf<String, String>()
        for (line in text.lineSequence()) {
            val i = line.indexOf('=')
            if (i <= 0) continue
            map[line.substring(0, i).trim()] = line.substring(i + 1).trim()
        }
        return map
    }

    private fun parseLog(kv: Map<String, String>): ApplyLog? {
        val id = kv["id"] ?: return null
        val done = kv["done"] == "1"
        val error = kv["error"].orEmpty().ifEmpty {
            if (done && kv["result"] != "ok") ERR_FAILED else ""
        }
        return ApplyLog(id, kv["mode"].orEmpty(), done, error, kv["dnd_mode"].orEmpty(), kv["warn"].orEmpty())
    }

    /** False when the thread was interrupted. */
    private fun pause(ms: Long): Boolean = try {
        Thread.sleep(ms)
        true
    } catch (_: InterruptedException) {
        false
    }

    // ------------------------------------------------------------- volumes

    /**
     * Normal-mode volumes for the script: saved value, or half of the maximum (0 = skip).
     * In Daily Sound ([noDnd]) the phone kept its own volumes in AI mode, so the current
     * ones are the owner's, unless Bageo has one turned down right now.
     */
    private fun normalVolumes(ctx: Context, noDnd: Boolean): List<Int> {
        val am = ctx.getSystemService(AudioManager::class.java) ?: return emptyList()
        val saved = readSavedVolumes(ctx)
        val trustCurrent = BuildConfig.STANDALONE && noDnd && !LocalAudioGuard(ctx).isMutingNow()
        return VOLUMES.map { v ->
            val max = try {
                am.getStreamMaxVolume(v.stream)
            } catch (_: Exception) {
                0
            }
            pickNormalVolume(
                current = streamVolume(am, v.stream),
                saved = saved[v.key],
                min = streamMin(am, v.stream),
                max = max,
                trustCurrent = trustCurrent,
            )
        }
    }

    /** Half of the maximum, when nothing was saved. */
    fun defaultVolume(max: Int): Int = ((max + 1) / 2).coerceAtLeast(1)

    /** One saved normal-phone volume ([KEY_VOICE_CALL], …); null when none was saved. */
    fun savedNormalVolume(ctx: Context, key: String): Int? = readSavedVolumes(ctx)[key]

    /**
     * The phone is still a normal phone: remember the owner's ringer and Do Not Disturb
     * before the script silences them. A later ordinary hand-back follows this, not the
     * silence Bageo sets. Nothing is saved while Bageo already has the volumes down.
     */
    private fun saveOwnerQuietIfOwners(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        if (!shouldSaveOwnerQuiet(
                Prefs.hasOwnerBeforeQuiet(ctx),
                LocalAudioGuard(ctx).isMutingNow(),
                enteringFromNormal = true,
            )
        ) {
            return
        }
        val am = ctx.getSystemService(AudioManager::class.java) ?: return
        val ringer = try {
            am.ringerMode
        } catch (_: Exception) {
            return
        }
        val filter = try {
            ctx.getSystemService(NotificationManager::class.java)?.currentInterruptionFilter
                ?: NotificationManager.INTERRUPTION_FILTER_UNKNOWN
        } catch (_: Exception) {
            NotificationManager.INTERRUPTION_FILTER_UNKNOWN
        }
        Prefs.saveOwnerBeforeQuiet(
            ctx,
            ringer,
            ownerDndAllows(
                filter,
                NotificationManager.INTERRUPTION_FILTER_ALL,
                NotificationManager.INTERRUPTION_FILTER_UNKNOWN,
            ),
        )
    }

    /**
     * A switch to AI ended. A daily-sound apply that worked has released Bageo's Do Not
     * Disturb; forget the guard's saved zeros so they are not written back. A switch that
     * did not release it, while the owner already asked for daily sound, is tried again
     * once the phone is idle. A Do Not Disturb the script cannot turn off is not retried.
     */
    private fun finishSilenceRelease(ctx: Context, target: String, id: String, result: Result) {
        if (!BuildConfig.STANDALONE || target != Prefs.PHONE_MODE_AI) return
        val released = result.ok && isNoDndId(id)
        if (released) {
            Prefs.setSilenceReleasePending(ctx, false)
            LocalAudioGuard(ctx).settleForDailySound()
            return
        }
        if (result.error == ERR_DND) return
        // A switch that was not the daily-sound apply still has to be followed by one.
        // A daily-sound apply that lost the race with a call is tried again. Other
        // failures (the module is not running) are not retried in a loop.
        val retryThis = !isNoDndId(id) || result.error == ERR_IN_CALL || result.error == ERR_BUSY
        if (retryThis && resyncAfterSwitch(
                Prefs.isAiCallEnabled(ctx),
                Prefs.isStandaloneDailySound(ctx),
                appliedNoDnd = false,
                releasePending = Prefs.isSilenceReleasePending(ctx),
            )
        ) {
            scheduleSilenceRelease(ctx)
        }
    }

    /**
     * `files/mode/normal_audio`: one `key=value` line per stream. Saved only while the
     * phone really is a normal phone (the module's mode file says so) and Bageo has
     * nothing turned down: the earpiece Bageo keeps at its lowest during AI calls must
     * never become the "normal" earpiece volume. An earpiece at its lowest keeps the value
     * saved before; the other volumes are saved as they are.
     */
    private fun saveNormalVolumes(ctx: Context) {
        val rootMode = readRootMode(ctx)
        if (rootMode != null && rootMode != Prefs.PHONE_MODE_NORMAL) {
            Log.i(TAG, "normal-phone volumes not saved: the module's mode file says $rootMode")
            return
        }
        if (LocalAudioGuard(ctx).isMutingNow()) {
            Log.i(TAG, "normal-phone volumes not saved: Bageo has the volumes turned down")
            return
        }
        val am = ctx.getSystemService(AudioManager::class.java) ?: return
        val previous = readSavedVolumes(ctx)
        val lines = VOLUMES.mapNotNull { v ->
            chooseSavedVolume(
                streamVolume(am, v.stream),
                previous[v.key],
                streamMin(am, v.stream),
                keepPreviousAtMin = v.stream == AudioManager.STREAM_VOICE_CALL,
            )?.let { "${v.key}=$it" }
        }
        if (lines.isEmpty()) return
        val file = File(appDir(ctx), AUDIO_FILE)
        val tmp = File(file.parentFile, "$AUDIO_FILE.tmp")
        try {
            tmp.writeText(lines.joinToString("\n", postfix = "\n"))
            if (!tmp.renameTo(file)) {
                tmp.delete()
                Log.w(TAG, "cannot save the normal-phone volumes")
            }
        } catch (e: Exception) {
            tmp.delete()
            Log.w(TAG, "cannot save the normal-phone volumes: ${e.message}")
        }
    }

    private fun streamVolume(am: AudioManager, stream: Int): Int? = try {
        am.getStreamVolume(stream)
    } catch (_: Exception) {
        null
    }

    private fun streamMin(am: AudioManager, stream: Int): Int = try {
        am.getStreamMinVolume(stream)
    } catch (_: Exception) {
        0
    }

    private fun readSavedVolumes(ctx: Context): Map<String, Int> = try {
        val file = File(appDir(ctx), AUDIO_FILE)
        if (file.isFile) parseSavedVolumes(file.readText()) else emptyMap()
    } catch (_: Exception) {
        emptyMap()
    }

    /** `key=value` lines; anything else is skipped. */
    fun parseSavedVolumes(text: String): Map<String, Int> =
        keyValues(text).mapNotNull { (k, v) -> v.toIntOrNull()?.let { k to it } }.toMap()

    private fun unmuteMicrophone(ctx: Context) {
        try {
            ctx.getSystemService(AudioManager::class.java)?.isMicrophoneMute = false
        } catch (e: Exception) {
            Log.w(TAG, "microphone unmute: ${e.message}")
        }
    }
}

/**
 * What a switch to [target] came to. [log] is the script's report (null: none in time),
 * [rootMode] the mode file as the helper reports it (null: unknown), [before] the mode the
 * app had. The mode is the file's, and a switch only counts as done when the file says
 * [target]. Top level, so it needs nothing from Android.
 */
internal fun formatModeRequestId(noDnd: Boolean, suffix: String = UUID.randomUUID().toString()): String =
    if (noDnd) "${PhoneModeManager.LOCAL_ID_PREFIX}nodnd-$suffix" else "${PhoneModeManager.LOCAL_ID_PREFIX}$suffix"

/**
 * Id an automatic retry of a failed switch must use ([PhoneModeManager.newModeRequestId]):
 * Daily Sound keeps `app-nodnd-`. A plain local id (`app-` + uuid) drops that flag and the
 * retry would apply full silent DND.
 */
internal fun retryModeRequestId(dailySound: Boolean, suffix: String = UUID.randomUUID().toString()): String =
    formatModeRequestId(dailySound, suffix)

/**
 * The order of [PhoneModeManager.syncFromRoot] once the wait for the module is over: [check]
 * runs when no switch holds the phone ([claim]), then [releaseSilence] asks for a Do Not
 * Disturb release still waiting; with a switch running it is asked for right away (it waits).
 */
internal fun startUpCheck(
    moduleReported: Boolean,
    claim: () -> Boolean,
    execute: (() -> Unit) -> Unit,
    check: () -> Unit,
    releaseSilence: () -> Unit,
) {
    if (!moduleReported) return
    if (!claim()) {
        releaseSilence()
        return
    }
    execute {
        check()
        releaseSilence()
    }
}

/**
 * [PhoneModeManager.isPhoneIdle]: no call anywhere. Any sign of a call wins: Bageo sees
 * one, Telecom has one, or TelephonyManager does not say IDLE. Only when TelephonyManager
 * cannot be read does the audio mode decide (in a call or ringing = busy).
 */
internal fun decidePhoneIdle(
    telephonyState: Int?,
    telecomInCall: Boolean?,
    bageoSeesCall: Boolean,
    audioMode: Int?,
): Boolean {
    if (bageoSeesCall || telecomInCall == true) return false
    if (telephonyState != null) return telephonyState == TelephonyManager.CALL_STATE_IDLE
    return audioMode != AudioManager.MODE_IN_CALL && audioMode != AudioManager.MODE_RINGTONE
}

/**
 * [PhoneModeManager.mayTakePhoneRoles] once the app's own copy says AI: [moduleMode] as the
 * module's helper reports it, [running] a run is going, [switchingToAi] this app runs a switch
 * to AI (whose script takes the roles anyway). A normal phone in the module, or a run that is
 * not this app's switch to AI, leaves the roles alone.
 */
internal fun decideTakeRoles(moduleMode: String, running: Boolean, switchingToAi: Boolean): Boolean =
    switchingToAi || (moduleMode != Prefs.PHONE_MODE_NORMAL && !running)

/**
 * Whether the call screener silences an incoming call. [appMode]: the app's copy of the mode,
 * null when its file exists but cannot be read (no file is AI, as before the switch existed).
 * [moduleMode]: the module's settled mode ([PhoneModeManager.settledModuleMode]), null when
 * unknown. A normal phone in the module always rings; an unreadable copy silences only what
 * the module confirms is an AI phone; otherwise the app's copy decides, as before.
 */
internal fun screeningSilences(appMode: String?, moduleMode: String?): Boolean = when {
    moduleMode == Prefs.PHONE_MODE_NORMAL -> false
    appMode == null -> moduleMode == Prefs.PHONE_MODE_AI
    else -> appMode == Prefs.PHONE_MODE_AI
}

/** What the standalone mode check ([PhoneModeManager.reconcileStandalone]) does. */
internal enum class ModeFix { KEEP, ADOPT_AI, ADOPT_NORMAL }

/**
 * The standalone mode check's decision. [moduleMode]: the module's mode, settled since this
 * boot (null: unknown, or a switch is unfinished). [bageoIsPhoneApp]: null when unknown.
 * [busy]: a switch runs or a call rings for the owner. The module's normal always wins;
 * its AI wins unless another app is the phone app (then the phone still rings as a
 * normal phone, and the next full start-up check sorts it out).
 */
internal fun decideModeFix(appMode: String, moduleMode: String?, bageoIsPhoneApp: Boolean?, busy: Boolean): ModeFix =
    when {
        busy || moduleMode == null || moduleMode == appMode -> ModeFix.KEEP
        moduleMode == Prefs.PHONE_MODE_NORMAL -> ModeFix.ADOPT_NORMAL
        moduleMode == Prefs.PHONE_MODE_AI && bageoIsPhoneApp != false -> ModeFix.ADOPT_AI
        else -> ModeFix.KEEP
    }

/** Daily Sound requests (`nodnd-`, `app-nodnd-`), as apply_mode.sh reads the id. */
internal fun isNoDndId(id: String): Boolean =
    id.startsWith("nodnd-") || id.startsWith("${PhoneModeManager.LOCAL_ID_PREFIX}nodnd-")

/**
 * Whether an alert should treat the phone's silence as Bageo's, not the owner's.
 * [silenceReleasePending]: the owner turned "Do Not Disturb while AI answers" off, but
 * the release has not finished (a call is up, or a switch has not ended).
 */
internal fun aiQuietForAlert(aiEnabled: Boolean, dailySound: Boolean, silenceReleasePending: Boolean): Boolean =
    aiEnabled && (!dailySound || silenceReleasePending)

/**
 * Turning daily sound on could not apply now (a call is up, or a switch is running), so
 * a later apply must release Bageo's Do Not Disturb.
 */
internal fun silenceReleaseNeeded(aiEnabled: Boolean, dailySoundNow: Boolean, couldNotApply: Boolean): Boolean =
    aiEnabled && dailySoundNow && couldNotApply

/**
 * After a switch ends, apply daily sound again when the release is still pending and
 * this apply did not already skip Do Not Disturb.
 */
internal fun resyncAfterSwitch(
    aiEnabled: Boolean,
    dailySoundNow: Boolean,
    appliedNoDnd: Boolean,
    releasePending: Boolean,
): Boolean = aiEnabled && dailySoundNow && releasePending && !appliedNoDnd

/**
 * Save the owner's ringer and Do Not Disturb only while entering AI answering from a
 * normal phone, and never over a record or while Bageo already has the volumes down.
 */
internal fun shouldSaveOwnerQuiet(hasRecord: Boolean, bageoMuting: Boolean, enteringFromNormal: Boolean): Boolean =
    enteringFromNormal && !hasRecord && !bageoMuting

/**
 * Whether the record saved on the way into AI answering is stale: the phone is a normal
 * phone and no run of the module's script can still make it an AI phone ([runGoing]).
 */
internal fun ownerQuietOver(phoneMode: String, runGoing: Boolean): Boolean =
    phoneMode == Prefs.PHONE_MODE_NORMAL && !runGoing

/** The owner's Do Not Disturb was off when the filter was all or unknown. */
internal fun ownerDndAllows(filter: Int, all: Int, unknown: Int): Boolean =
    filter == all || filter == unknown

/**
 * One normal-mode volume for the script. A current value counts only when
 * [trustCurrent] and above the stream's lowest step [min]; then the saved one; then half
 * of the maximum. Never zero (a normal phone rings); 0 only for a stream the phone lacks.
 */
internal fun pickNormalVolume(current: Int?, saved: Int?, min: Int, max: Int, trustCurrent: Boolean): Int {
    if (max <= 0) return 0
    val fromCurrent = current?.takeIf { trustCurrent && it > min }
    val half = ((max + 1) / 2).coerceAtLeast(1)
    return (fromCurrent ?: saved?.takeIf { it > 0 } ?: half).coerceIn(1, max)
}

/**
 * The normal-phone volume to save: the current one. With [keepPreviousAtMin] (the
 * earpiece, which Bageo keeps at its lowest step [min] in AI calls) a current value at
 * [min] keeps the older one when there is one.
 */
internal fun chooseSavedVolume(current: Int?, previous: Int?, min: Int, keepPreviousAtMin: Boolean = true): Int? {
    if (current == null) return previous
    if (keepPreviousAtMin && current <= min && previous != null) return previous
    return current
}

internal fun resolveOutcome(
    target: String,
    before: String,
    log: PhoneModeManager.ApplyLog?,
    rootMode: String?,
): PhoneModeManager.Result {
    if (log == null) return PhoneModeManager.Result(false, before, PhoneModeManager.ERR_FAILED)
    val mode = rootMode ?: before
    if (log.ok && mode == target) return PhoneModeManager.Result(true, mode, "", warning = log.warning)
    return PhoneModeManager.Result(
        false,
        mode,
        log.error.ifEmpty { PhoneModeManager.ERR_FAILED },
        log.dndMode,
    )
}

/**
 * How a switch to [target] that timed out really ended, once the helper reports no run:
 * from its own [log] when that came in, else from the mode file ([rootMode]) alone.
 */
internal fun lateOutcome(
    target: String,
    before: String,
    log: PhoneModeManager.ApplyLog?,
    rootMode: String,
): PhoneModeManager.Result = when {
    log != null && log.done -> resolveOutcome(target, before, log, rootMode)
    rootMode == target -> PhoneModeManager.Result(true, rootMode, "")
    else -> PhoneModeManager.Result(false, rootMode, PhoneModeManager.ERR_FAILED)
}

/** Once the helper has reported: run the switch, or the phone is already in [target]. */
internal enum class BootResume { COMPLETE, RESTORE }

internal fun decideBootResume(target: String, actualMode: String): BootResume =
    if (actualMode == target) BootResume.RESTORE else BootResume.COMPLETE

/**
 * What a standalone switch does while the phone may still be starting.
 * [SEND] always goes through the ordinary switch, including when the wait limit is
 * reached: never a failure that skips the request.
 */
internal enum class BootReadiness { WAIT, SEND }

internal fun decideBootReadiness(
    hasCurrentState: Boolean,
    moduleOk: Boolean,
    elapsedMs: Long,
    waitLimitMs: Long,
): BootReadiness =
    if (moduleOk && !hasCurrentState && elapsedMs < waitLimitMs) BootReadiness.WAIT else BootReadiness.SEND

internal enum class HeldSend { OVER, AGAIN }

internal enum class HeldResult { SHOW, AGAIN, HIDE }

/** How a switch sent during the boot wait goes on. */
internal fun afterHeldSwitch(ok: Boolean, error: String, held: Boolean, withinWindow: Boolean): HeldResult = when {
    ok -> HeldResult.SHOW
    // A newer owner switch took over: this failure is no longer theirs to see.
    !held -> HeldResult.HIDE
    withinWindow && (error == PhoneModeManager.ERR_BUSY || error == PhoneModeManager.ERR_IN_CALL) -> HeldResult.AGAIN
    else -> HeldResult.SHOW
}

/** Wall-clock boot time implied by the state file matches this boot, within [slackSec]. */
internal fun stateLooksCurrent(
    updatedSec: Long?,
    uptimeSec: Long?,
    bootSec: Long,
    slackSec: Long,
): Boolean = updatedSec != null && uptimeSec != null &&
    kotlin.math.abs(updatedSec - uptimeSec - bootSec) <= slackSec

/**
 * The state's uptime can belong to this boot. A file from a longer previous boot
 * has an uptime past [elapsedSec]; a this-boot file whose wall clock moved does not.
 */
internal fun stateUptimeFitsThisBoot(uptimeSec: Long?, elapsedSec: Long, slackSec: Long): Boolean =
    uptimeSec != null && uptimeSec <= elapsedSec + slackSec

/** An owner switch moves the epoch. A silence-release re-apply does not. */
internal fun nextOwnerEpoch(epoch: Int, ownerChoice: Boolean): Int =
    if (ownerChoice) epoch + 1 else epoch

internal enum class HeldSwitch { KEEP, DROP }

/** A newer owner switch drops the held target. The same epoch keeps it. */
internal fun heldSwitchAfter(heldEpoch: Int, nowEpoch: Int): HeldSwitch =
    if (nowEpoch == heldEpoch) HeldSwitch.KEEP else HeldSwitch.DROP

internal enum class DialerWatch { WAIT, DONE, STOP }

/** Leaving AI mode, or a switch to a normal phone, ends the dialer wait with no error. */
internal fun decideDialerWatch(isDefault: Boolean, aiEnabled: Boolean, switchingToNormal: Boolean): DialerWatch =
    when {
        !aiEnabled || switchingToNormal -> DialerWatch.STOP
        isDefault -> DialerWatch.DONE
        else -> DialerWatch.WAIT
    }

internal enum class BootCall { KEEP_WAITING, SEND }

/** A call during the boot wait is not an immediate in-call failure. The same limit still applies. */
internal fun decideCallDuringBootWait(inCall: Boolean, elapsedMs: Long, limitMs: Long): BootCall =
    if (inCall && elapsedMs < limitMs) BootCall.KEEP_WAITING else BootCall.SEND

private enum class BootPoll { READY, TIMEOUT, DROPPED }

/** Digits and `+`, `*`, `#` only, at most [DIALABLE_NUMBER_MAX] characters. */
internal const val DIALABLE_NUMBER_MAX = 32

internal fun dialableNumber(raw: String?): String {
    if (raw.isNullOrEmpty()) return ""
    val out = StringBuilder()
    for (ch in raw) {
        if (ch in '0'..'9' || ch == '+' || ch == '*' || ch == '#') {
            if (out.length >= DIALABLE_NUMBER_MAX) break
            out.append(ch)
        }
    }
    return out.toString()
}
