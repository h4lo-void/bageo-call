// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.telecom.Call

/**
 * Standalone: the call screen and its buttons work on the one call they show (its
 * instance from [SilentInCallService]), never on whatever call is up now: a screen left
 * from a call that ended must not answer, decline or close the next one. Plain Kotlin,
 * tested on a computer.
 */
internal object CallScreenRules {
    /** After "answer", the call must be up within this time, else the owner is told it failed. */
    const val ANSWER_WAIT_MS = 6_000L

    /**
     * The agent's `answer_plan` reason when the AI cannot take calls now (no key, AI off,
     * warm-up failed): the call rings for the owner as such, not as an important caller.
     */
    const val REASON_AI_UNAVAILABLE = "ai_unavailable"

    /** An owner pickup ([REASON_AI_UNAVAILABLE]) because the AI cannot answer, not a whitelist caller. */
    fun isAiUnavailable(reason: String): Boolean = reason.trim() == REASON_AI_UNAVAILABLE

    /** What the in-call service knows of the screen's call. */
    enum class Seen {
        /** The in-call service is not bound (yet): nothing is known, so nothing changes. */
        NOT_BOUND,
        /** That call is no longer there (Telecom removed it). */
        GONE,
        /** That call is there; its state is known. */
        LIVE,
    }

    /** The screen closes only when its own call ended, never because it cannot see it for a moment. */
    fun shouldClose(seen: Seen, state: Int?): Boolean = when (seen) {
        Seen.NOT_BOUND -> false
        Seen.GONE -> true
        Seen.LIVE -> state == Call.STATE_DISCONNECTED || state == Call.STATE_DISCONNECTING
    }

    /**
     * A button of the screen of call [buttonInstance] acts on call [targetInstance] (the
     * call that rings now, or the AI's call now) only when it is the same call. A button
     * that names no call (0, an older notice) acts on nothing: the call there is now may be
     * another one than the button was shown for. Callers that know which call a screen
     * shows pass that call instead.
     */
    fun buttonTargets(buttonInstance: Long, targetInstance: Long): Boolean =
        targetInstance != 0L && buttonInstance != 0L && buttonInstance == targetInstance

    enum class AnswerWait { WAITING, CONNECTED, FAILED }

    /**
     * After "answer" was sent at [sentAt]: the screen shows the call controls once the
     * system reports the call up, and says the answer failed when it still rings after
     * [ANSWER_WAIT_MS].
     */
    fun answerWait(sentAt: Long, now: Long, state: Int?): AnswerWait = when {
        state == Call.STATE_ACTIVE || state == Call.STATE_HOLDING -> AnswerWait.CONNECTED
        now - sentAt >= ANSWER_WAIT_MS -> AnswerWait.FAILED
        else -> AnswerWait.WAITING
    }
}
