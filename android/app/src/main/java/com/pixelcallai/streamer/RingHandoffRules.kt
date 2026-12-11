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
     * [Kind.IMPORTANT] (whitelist ringing directly, urgent prompt) gets through only the
     * silence Bageo made itself ([aiQuiet]: the silent AI mode turned the ring volume to
     * zero and Do Not Disturb on); a silent or vibrating ringer or Do Not Disturb the owner
     * set follow the phone's rules ([alertFor]), Do Not Disturb letting through only the
     * callers it allows. [Kind.EMERGENCY] (the emergency service calling back, any call
     * within an hour of an emergency call) always rings and vibrates.
     */
    fun alertFor(
        kind: Kind,
        ringer: Ringer,
        dndAllowsCall: Boolean,
        vibrateWhenRinging: Boolean,
        aiQuiet: Boolean,
    ): Alert = when {
        kind == Kind.EMERGENCY -> Alert(sound = true, vibrate = true, passSilence = true)
        kind == Kind.IMPORTANT && aiQuiet -> Alert(sound = true, vibrate = true, passSilence = true)
        else -> alertFor(ringer, dndAllowsCall, vibrateWhenRinging)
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
}
