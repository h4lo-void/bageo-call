// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

/**
 * Standalone: when a ringing call goes back to the owner, and how the phone alerts the
 * owner then. Plain logic without Android, so it is tested on a computer; [OwnerRing]
 * and [SilentInCallService] do the work.
 */
internal object RingHandoffRules {
    /** AI mode: the call service has this long to take a ringing call before the owner gets it. */
    const val CLAIM_TIMEOUT_MS = 2_000L

    /** The service took the call: look again this often, in case it stops before answering. */
    const val RECHECK_MS = 2_000L

    enum class Next {
        /** Look again later. */
        WAIT,
        /** Ring the owner now. */
        HAND_TO_OWNER,
        /** Nothing more to do: the call stopped ringing, or the owner already has it. */
        DONE,
    }

    /**
     * One look at a ringing call, [waitedMs] after it started ringing. A normal phone never
     * waits (Bageo does not answer there). In AI mode the call waits while the call service
     * has it ([serviceTookIt]); the service hands it over itself when the AI cannot answer.
     * When the service has not taken it within [CLAIM_TIMEOUT_MS] (not running, or it did
     * not see the ring), the owner gets it.
     */
    fun next(
        stillRinging: Boolean,
        aiMode: Boolean,
        serviceTookIt: Boolean,
        ownerHasIt: Boolean,
        waitedMs: Long,
    ): Next = when {
        !stillRinging || ownerHasIt -> Next.DONE
        !aiMode -> Next.HAND_TO_OWNER
        serviceTookIt -> Next.WAIT
        waitedMs < CLAIM_TIMEOUT_MS -> Next.WAIT
        else -> Next.HAND_TO_OWNER
    }

    /** How long until the next look after a [Next.WAIT]. */
    fun nextLookInMs(waitedMs: Long): Long =
        if (waitedMs < CLAIM_TIMEOUT_MS) CLAIM_TIMEOUT_MS - waitedMs else RECHECK_MS

    enum class Ringer { NORMAL, VIBRATE, SILENT }

    /**
     * [passSilence]: the ring and vibration ask to pass Do Not Disturb, and a ring volume
     * at zero is raised for the ring only (the silent AI mode's own silence, or an
     * emergency). The sound always plays as a ringtone, at the ring volume.
     */
    class Alert(val sound: Boolean, val vibrate: Boolean, val passSilence: Boolean = false)

    /** Who the owner is alerted for: an ordinary ring, an important person, an emergency. */
    enum class Kind { ORDINARY, IMPORTANT, EMERGENCY }

    /**
     * The owner's ringer and Do Not Disturb from before AI answering silenced the phone.
     * Absent when nothing was saved (a handed-back ordinary call then rings).
     */
    class OwnerBefore(val ringer: Ringer, val dndAllowsCall: Boolean)

    /**
     * [Kind.IMPORTANT] (whitelist ringing directly, urgent prompt) gets through only the
     * silence Bageo made itself ([aiQuiet]: the silent AI mode turned the ring volume to
     * zero and Do Not Disturb on, including a release that has not finished); a silent or
     * vibrating ringer or Do Not Disturb the owner set follow the phone's rules ([alertFor]),
     * Do Not Disturb letting through only the callers it allows. [Kind.EMERGENCY] always
     * rings and vibrates. [Kind.ORDINARY] while [aiQuiet] is a call the AI did not take,
     * handed back: it follows [ownerBefore], not the silence Bageo set. No record rings
     * and vibrates. [passSilence] is only for that ring; the quiet AI state is put back
     * when the alert stops. Sales, blacklist and fraud calls are not handed here.
     */
    fun alertFor(
        kind: Kind,
        ringer: Ringer,
        dndAllowsCall: Boolean,
        vibrateWhenRinging: Boolean,
        aiQuiet: Boolean,
        ownerBefore: OwnerBefore? = null,
    ): Alert = when {
        kind == Kind.EMERGENCY -> Alert(sound = true, vibrate = true, passSilence = true)
        kind == Kind.IMPORTANT && aiQuiet -> Alert(sound = true, vibrate = true, passSilence = true)
        kind == Kind.ORDINARY && aiQuiet -> handedOrdinary(ownerBefore, vibrateWhenRinging)
        else -> alertFor(ringer, dndAllowsCall, vibrateWhenRinging)
    }

    /**
     * A call the AI did not take, handed back while AI answering has the phone quiet.
     * Follow the owner's settings from before that silence. No record: ring and vibrate.
     * [passSilence] so Bageo's own Do Not Disturb and zero ring volume do not block the
     * parts that should play. The alert does not leave Do Not Disturb off.
     */
    fun handedOrdinary(ownerBefore: OwnerBefore?, vibrateWhenRinging: Boolean): Alert {
        val before = ownerBefore ?: return Alert(sound = true, vibrate = true, passSilence = true)
        val base = alertFor(before.ringer, before.dndAllowsCall, vibrateWhenRinging)
        return if (base.sound || base.vibrate) Alert(base.sound, base.vibrate, passSilence = true) else base
    }

    /** Ringer mode as Android reports it ([silent] / [vibrate] are the platform constants). */
    fun ringerOf(mode: Int, silent: Int, vibrate: Int): Ringer = when (mode) {
        silent -> Ringer.SILENT
        vibrate -> Ringer.VIBRATE
        else -> Ringer.NORMAL
    }

    /**
     * Ring volume to put back at start for one a ring raised from zero and could not put
     * back (the app was stopped meanwhile): [before] while the volume is still the raised
     * one and the phone is still in the mode it was raised in ([sameModeAsRaise]), else
     * nothing (the owner or a mode switch has set it since).
     */
    fun ringVolumeToRestore(before: Int, raisedTo: Int, current: Int, sameModeAsRaise: Boolean): Int? =
        if (sameModeAsRaise && current == raisedTo && before != raisedTo) before else null

    /**
     * An alert that passes Bageo's silence does not turn Do Not Disturb off. [wasOn] stays.
     */
    fun dndStaysAfterPassedSilence(wasOn: Boolean): Boolean = wasOn

    /**
     * The phone's own settings decide: Do Not Disturb that does not let this call through
     * means no sound and no vibration; a silent ringer the same; a vibrating ringer only
     * vibrates; a normal ringer rings and vibrates when "vibrate for calls" is on.
     */
    fun alertFor(ringer: Ringer, dndAllowsCall: Boolean, vibrateWhenRinging: Boolean): Alert = when {
        !dndAllowsCall -> Alert(sound = false, vibrate = false)
        ringer == Ringer.SILENT -> Alert(sound = false, vibrate = false)
        ringer == Ringer.VIBRATE -> Alert(sound = false, vibrate = true)
        else -> Alert(sound = true, vibrate = vibrateWhenRinging)
    }

    enum class Sound { NONE, RINGTONE, CALL_WAITING_TONE }

    /**
     * The sound of a call handed to the owner: the ringtone, or the call-waiting tone in
     * the earpiece while another call is up ([otherCallUp]), as the phone app does.
     */
    fun soundFor(alert: Alert, otherCallUp: Boolean): Sound = when {
        !alert.sound -> Sound.NONE
        otherCallUp -> Sound.CALL_WAITING_TONE
        else -> Sound.RINGTONE
    }
}

/**
 * The calls handed to the owner ([OwnerRing]) while they are there, and which one alerts.
 * Usually one; during the hour after an emergency call a second call (perhaps the
 * emergency service calling back) may ring next to one that rings or is up, and it must
 * alert too. Plain Kotlin, tested on a computer; main thread.
 */
internal class HandedCalls {
    /** One handed call ([instanceId] 0 = not known). [settled]: the owner answered or declined it, or it went up. */
    class Handed(val instanceId: Long, val caller: String, val aiMissed: Boolean, val emergency: Boolean) {
        var settled = false
            internal set
    }

    private val calls = ArrayList<Handed>()

    val isEmpty: Boolean get() = calls.isEmpty()

    /** The call the alert, the ring notice and the call screen are about: the newest one still ringing. */
    fun alerting(): Handed? = calls.lastOrNull { !it.settled }

    /**
     * Call [instanceId] is handed over: true when it is added (it alerts now). The same
     * call again adds nothing; a call not known (0) is added only when none is handed (it
     * may be one already handed). Next to a call that still rings for the owner only an
     * [emergency] call is added; next to calls the owner answered or declined, any call.
     */
    fun add(instanceId: Long, caller: String, aiMissed: Boolean, emergency: Boolean): Handed? {
        if (calls.isNotEmpty()) {
            if (instanceId == 0L) return null
            if (calls.any { it.instanceId == instanceId }) return null
            if (!emergency && calls.any { !it.settled }) return null
        }
        val h = Handed(instanceId, caller, aiMissed, emergency)
        calls += h
        return h
    }

    /** Handed call [instanceId]; 0 = the one that alerts. A call handed as unknown (0) stands for any call. */
    fun find(instanceId: Long): Handed? =
        if (instanceId == 0L) {
            alerting()
        } else {
            calls.firstOrNull { it.instanceId == instanceId } ?: calls.firstOrNull { it.instanceId == 0L }
        }

    /** Call [instanceId] (0 = the one that alerts) was answered or declined, or went up: it alerts no more. */
    fun settle(instanceId: Long): Handed? = find(instanceId)?.also { it.settled = true }

    /** Call [instanceId] ended ([noCallsLeft]: every call did): the handed calls that went with it. */
    fun remove(instanceId: Long, noCallsLeft: Boolean): List<Handed> {
        val gone = if (noCallsLeft) {
            calls.toList()
        } else {
            calls.filter { it.instanceId == 0L || (instanceId != 0L && it.instanceId == instanceId) }
        }
        calls.removeAll(gone.toSet())
        return gone
    }
}
