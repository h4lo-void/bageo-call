// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Intent
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.telecom.Call
import android.telecom.CallAudioState
import android.telecom.DisconnectCause
import android.telecom.InCallService
import android.telecom.PhoneAccountHandle
import android.telecom.TelecomManager
import android.telecom.VideoProfile
import android.telephony.SubscriptionManager
import android.telephony.TelephonyManager
import android.util.Log
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * UI InCallService — silence + arm pipeline, **do not answer** until
 * [CallAudioService] confirms the agent connection is ready (connect first,
 * then answer). Only the primary in-call UI while holding ROLE_DIALER.
 *
 * In AI mode it also:
 * - keeps each call's number and SIM ([CallInfo]); a new call first drops the previous
 *   call's, so a hidden number never inherits the last caller's;
 * - rejects a second call that rings while another call is up (call waiting), tells
 *   [CallAudioService] (`call_waiting_rejected`) and leaves the first call untouched;
 * - leaves a call dialed by hand on the phone alone: not muted, no AI. Calls the agent
 *   asked for (`place_call`) are not "by hand": that is decided once per call, when it is
 *   added ([CallInfo.agentCallback]), so clearing the agent's pending call later cannot
 *   turn a callback into a call by hand;
 * - treats an emergency call (dialed here, or the emergency service calling back) as the
 *   owner's own in every case: never muted, declined, taken for the agent's call or
 *   given to the AI ([CallSafety]).
 *
 * Standalone, in both modes: an incoming call first brings the app's mode in line with
 * the phone ([PhoneModeManager.reconcileStandalone]); Bageo got the call, so it is the
 * phone app. A ringing call the call service does not take within
 * [RingHandoffRules.CLAIM_TIMEOUT_MS] (AI mode), or any ringing call of a normal phone,
 * rings for the owner through [OwnerRing], which does not need [CallAudioService].
 */
class SilentInCallService : InCallService() {
    /** Number and SIM of one call as the agent gets them. [callerId] "" = hidden or unknown. */
    data class CallInfo(
        val instanceId: Long,
        val callerId: String,
        val simCountry: String,
        val simSubId: Int?,
        /** Placed from this phone (by hand or for the agent). */
        val outgoing: Boolean,
        /** Placed for the agent's `place_call` (outgoing while it was pending when the call was added). */
        val agentCallback: Boolean,
        /** An emergency call or an emergency service calling back ([CallSafety.isOwnersOnly]). */
        val ownersOnly: Boolean = false,
    ) {
        /** Dialed by hand by the owner, or an emergency call: never muted, no AI. */
        val ownCall: Boolean get() = (outgoing && !agentCallback) || ownersOnly
    }

    private class SimInfo(val country: String, val subId: Int?)

    /** Standalone: ringing calls being watched, by instance, with when they started ringing (main thread). */
    private val ringWatch = HashMap<Long, Long>()
    private val ringHandler = Handler(Looper.getMainLooper())

    override fun onCreate() {
        super.onCreate()
        activeService = this
        // Started again during a call (the app's process was stopped): who has the call
        // comes back before Telecom hands the calls over.
        if (BuildConfig.STANDALONE) {
            CallStateStore.load(this)
            EmergencyPause.showNotice(this)
            OwnerRing.restoreLeftRingVolume(this)
        }
    }

    override fun onDestroy() {
        ringHandler.removeCallbacksAndMessages(null)
        ringWatch.clear()
        if (activeService === this) {
            // A destroyed service must not leave a conference add-call job running: that
            // would keep continuesCall() true and hijack the next call into adoptContinuation().
            addCallHandler.removeCallbacksAndMessages(null)
            addJob = null
            activeService = null
            liveCalls.clear()
            callInstances.clear()
            callInfos.clear()
            activeCall = null
            activeCallInstance.set(NO_CALL_INSTANCE)
        }
        // Unbound with a call still ringing for the owner: stop it, and note it as missed.
        if (BuildConfig.STANDALONE) OwnerRing.onCallRemoved(this, NO_CALL_INSTANCE, noCallsLeft = true)
        super.onDestroy()
    }

    override fun onCallAdded(call: Call) {
        super.onCallAdded(call)
        liveCalls.add(call)
        val instanceId = callInstances.computeIfAbsent(call) { nextCallInstance.incrementAndGet() }
        if (BuildConfig.STANDALONE && isIncomingDirection(call)) {
            // Telecom gave this call to Bageo, so Bageo is the phone app: the app's mode
            // follows the phone's before anything decides who takes the call.
            PhoneModeManager.reconcileStandalone(this, "incoming call", bageoIsPhoneApp = true)
        }
        // A call that rings while another is up is declined first, also during a whitelist
        // urgent call's merge: it is never taken as a part of that call (the owner is
        // talking on it). Calls the merge itself makes are told apart by isMergeMadeCall.
        val outgoing = try {
            call.details.callDirection == Call.Details.DIRECTION_OUTGOING
        } catch (_: Exception) {
            false
        }
        // An emergency call, or an emergency service calling back: the owner's, always.
        // Within an hour of an emergency call the owner dialed, every incoming call is
        // (the callback often comes as an ordinary call).
        val afterEmergencyDial = BuildConfig.STANDALONE && !outgoing && EmergencyPause.isActive(this)
        val ownersOnly = CallSafety.ownersOnlyCall(this, call, outgoing, handleOf(call), afterEmergencyDial)
        if (BuildConfig.STANDALONE && outgoing && ownersOnly) EmergencyPause.onEmergencyDialed(this)
        // The app was restarted during this very call: who had it comes back (only for
        // this call; a saved state of another call is not applied).
        if (BuildConfig.STANDALONE) {
            CallStateStore.matchCall(callKeyOf(call))?.let { CallAudioService.adoptRestoredState(it) }
        }
        val job = addJob
        val madeByMerge = job != null && job.continuesCall() && isMergeMadeCall(call)
        if (CallSafety.rejectsAsCallWaiting(madeByMerge, ownersOnly, Prefs.isAiCallEnabled(this)) { isWaitingCall(call) }) {
            rejectWaitingCall(call, instanceId)
            return
        }
        // Whitelist urgent call: the owner leg and the merged conference are handled apart.
        if (!ownersOnly && adoptForAddCall(call, instanceId)) return
        val current = activeCall
        if (current == null || current !in liveCalls || !isEstablishedCall(current)) {
            selectActiveCall(call, instanceId)
        }
        val state = call.state
        // Decided now, for this call only: the agent's pending place_call is the call it
        // asked for. Later changes of that pending state do not change this call.
        val agentCallback = CallSafety.isAgentCallback(outgoing, CallAudioService.isAgentCallbackPending(), ownersOnly)
        val info = stashCallInfo(call, instanceId, outgoing, agentCallback, ownersOnly)
        val ownCall = info.ownCall
        Log.i(
            TAG,
            "onCallAdded state=$state instance=$instanceId caller_len=${info.callerId.length} " +
                "sim_country=${info.simCountry.ifEmpty { "?" }} sim_sub_id=${info.simSubId ?: "?"} " +
                "outgoing=$outgoing agent_callback=$agentCallback own=$ownCall emergency=$ownersOnly",
        )
        if (ownCall || (BuildConfig.STANDALONE && CallAudioService.isOwnerHandlingCall())) {
            // Dialed by hand or taken over by the owner: never muted, no AI.
            if (Prefs.isAiCallEnabled(this)) Log.i(TAG, "owner call — not muted, AI not attached")
            if (ownersOnly) unmuteOwnCall()
            if (BuildConfig.STANDALONE && ownersOnly && !outgoing &&
                (state == Call.STATE_RINGING || state == Call.STATE_NEW)
            ) {
                // The emergency service calls back (or any call within an hour of the
                // owner's emergency call): it rings for the owner, past Do Not Disturb and
                // the silent AI mode.
                val why = if (afterEmergencyDial) "within an hour of an emergency call" else "emergency callback"
                OwnerRing.handToOwner(this, instanceId, info.callerId, aiMissed = false, why = why, emergency = true)
            } else if (BuildConfig.STANDALONE && ownCall && Prefs.isAiCallEnabled(this)) {
                // Standalone: a call the owner dials (from Bageo's dial pad, contacts, a
                // browser, maps…) gets the call screen right away. Calls the agent dials are
                // not "own".
                CallAudioService.showOwnCallScreen(this, info.callerId, instanceId)
            }
        } else if (!BuildConfig.STANDALONE) {
            // Bridge: as before the standalone ring signal (NEW counts as a ring here).
            ensureArmed(info.callerId, instanceId)
            LocalAudioGuard(this).applyHardMute()
            forceMuteCall(call)
            when (state) {
                Call.STATE_RINGING, Call.STATE_NEW -> {
                    // Do NOT answer here — CallAudioService waits for the agent first.
                    Log.i(TAG, "RINGING — defer answer to CallAudioService (agent gate)")
                    forceMuteCall(call)
                    LocalAudioGuard(this).applyHardMute()
                }
                Call.STATE_ACTIVE -> {
                    forceMuteCall(call)
                    selectActiveCall(call, instanceId)
                    signalCallActive(info.callerId, instanceId)
                }
                Call.STATE_CONNECTING, Call.STATE_DIALING -> {
                    forceMuteCall(call)
                }
            }
        } else {
            ensureArmed(info.callerId, instanceId)
            LocalAudioGuard(this).silenceRingingCall()
            forceMuteCall(call)
            when (state) {
                Call.STATE_RINGING -> {
                    // Do NOT answer here — CallAudioService waits for the agent first.
                    Log.i(TAG, "RINGING — defer answer to CallAudioService (agent gate)")
                    forceMuteCall(call)
                    LocalAudioGuard(this).silenceRingingCall()
                    signalCallRinging(info.callerId, instanceId)
                    watchRing(info.callerId, instanceId)
                }
                Call.STATE_NEW -> {
                    // NEW is also the first state of a call this phone dials: only an
                    // incoming one is a ring.
                    if (!outgoing) {
                        Log.i(TAG, "NEW incoming — defer answer to CallAudioService (agent gate)")
                        forceMuteCall(call)
                        signalCallRinging(info.callerId, instanceId)
                        watchRing(info.callerId, instanceId)
                    }
                }
                Call.STATE_ACTIVE -> {
                    forceMuteCall(call)
                    selectActiveCall(call, instanceId)
                    signalCallActive(info.callerId, instanceId)
                }
                Call.STATE_CONNECTING, Call.STATE_DIALING -> {
                    forceMuteCall(call)
                }
            }
        }
        call.registerCallback(object : Call.Callback() {
            override fun onStateChanged(call: Call, state: Int) {
                Log.i(TAG, "call state -> $state instance=$instanceId")
                if (state == Call.STATE_DISCONNECTED) noteDisconnectCause(call, instanceId)
                // A call that rang for the owner is up: stop ringing (every mode, owner or not).
                if (BuildConfig.STANDALONE && state == Call.STATE_ACTIVE) {
                    OwnerRing.onCallActive(this@SilentInCallService, instanceId)
                }
                // The owner's own call or an AI call taken over by owner: never muted, never handed back to AI.
                if (isOwnCall(call) || (BuildConfig.STANDALONE && CallAudioService.isOwnerHandlingCall())) {
                    if (state == Call.STATE_ACTIVE && BuildConfig.STANDALONE) {
                        signalCallActive(refreshCallerId(call, instanceId), instanceId)
                    }
                    return
                }
                // Answered on a headset, car or watch before the AI answered: the owner
                // took it, so it is not muted ([CallAudioService] gives it to the owner).
                if (BuildConfig.STANDALONE && state == Call.STATE_ACTIVE && CallAudioService.isRingAnsweredOutsideBageo(instanceId)) {
                    if (call in liveCalls) selectActiveCall(call, instanceId)
                    signalCallActive(refreshCallerId(call, instanceId), instanceId)
                    return
                }
                forceMuteCall(call)
                if (state == Call.STATE_ACTIVE) {
                    if (call !in liveCalls) return
                    selectActiveCall(call, instanceId)
                }
                if (!BuildConfig.STANDALONE) {
                    // Bridge: as before the standalone ring signal.
                    if (state == Call.STATE_ACTIVE || state == Call.STATE_RINGING) {
                        LocalAudioGuard(this@SilentInCallService).applyHardMute()
                        ensureArmed(refreshCallerId(call, instanceId), instanceId)
                    }
                    if (state == Call.STATE_ACTIVE) {
                        signalCallActive(refreshCallerId(call, instanceId), instanceId)
                    }
                    return
                }
                if (state == Call.STATE_ACTIVE || state == Call.STATE_RINGING) {
                    val cid = refreshCallerId(call, instanceId)
                    LocalAudioGuard(this@SilentInCallService).silenceRingingCall()
                    ensureArmed(cid, instanceId)
                    if (state == Call.STATE_RINGING) {
                        signalCallRinging(cid, instanceId)
                        watchRing(cid, instanceId)
                    } else {
                        signalCallActive(cid, instanceId)
                    }
                }
            }
        })
    }

    override fun onCallRemoved(call: Call) {
        super.onCallRemoved(call)
        liveCalls.remove(call)
        val instanceId = callInstances.remove(call) ?: NO_CALL_INSTANCE
        noteDisconnectCause(call, instanceId)
        if (BuildConfig.STANDALONE) {
            ringWatch.remove(instanceId)
            OwnerRing.onCallRemoved(this, instanceId, noCallsLeft = liveCalls.isEmpty())
        }
        // Whitelist urgent call: while the merge runs (and after it) the original call's
        // instance goes on in the calls the merge makes, even before they show up.
        val job = addJob
        val keepsOriginal = job != null && job.continuesCall() && instanceId == job.originalInstance
        // No call left: nobody has a call, also when the call service is not running.
        if (BuildConfig.STANDALONE && liveCalls.isEmpty() && !keepsOriginal) CallAudioService.onNoCallsLeft()
        // A merged conference keeps the original call's instance: keep its info too.
        if (!keepsOriginal && !callInstances.containsValue(instanceId)) callInfos.remove(instanceId)
        // Every mode (normal phone mode never reaches CallAudioService's cleanup): with
        // no call left, nothing stored may outlive it (number, SIM country, sub id).
        if (liveCalls.isEmpty()) Prefs.clearLastCallInfo(this)
        // A rejected waiting call was never selected: removing it changes nothing for
        // the call that stays up (no replacement, no CALL_ENDED).
        val removedActiveCall = activeCallInstance.compareAndSet(instanceId, NO_CALL_INSTANCE)
        if (removedActiveCall) {
            // A call with the same instance (the merged conference) goes on as this call.
            val sameInstance = liveCalls.firstOrNull { callInstances[it] == instanceId }
            if (keepsOriginal && sameInstance == null) {
                // The merge ended the original call before its conference showed up: keep
                // the instance (no CALL_ENDED, no media switch) — the conference takes it.
                val stand = liveCalls.firstOrNull { it.state != Call.STATE_DISCONNECTED }
                activeCall = stand
                activeCallInstance.set(instanceId)
                Log.i(TAG, "add_call id=${job?.id}: original call removed during the merge — instance=$instanceId kept for the conference")
            } else (sameInstance ?: preferredLiveCall())?.let { replacement ->
                selectActiveCall(replacement, callInstances[replacement] ?: NO_CALL_INSTANCE)
            } ?: run {
                activeCall = null
            }
        }
        val continued = removedActiveCall && activeCallInstance.get() == instanceId
        Log.i(TAG, "onCallRemoved instance=$instanceId selected=$removedActiveCall continued=$continued")
        addJob?.let { onAddCallRemoved(it, call) }
        if (removedActiveCall && !continued) {
            signalCallEnded(instanceId)
        }
    }

    override fun onCanAddCallChanged(canAddCall: Boolean) {
        // no UI
    }

    /**
     * Whitelist urgent call: take the owner's leg or the merged conference out of the
     * normal handling. The leg is muted and never armed (no second AI session); the
     * conference keeps the original call's instance (same media session and call_end).
     * True when the call was taken.
     */
    private fun adoptForAddCall(call: Call, instanceId: Long): Boolean {
        val job = addJob ?: return false
        if (call === job.original || call === job.leg) return false
        // During the merge and after it, every new call is this call going on (Pixel 9 /
        // Tello: the merge ends both calls and adds the caller and the owner as
        // participants plus a PROPERTY_CONFERENCE host). Never a new call, never the AI.
        if (job.continuesCall()) {
            adoptContinuation(job, call, instanceId)
            return true
        }
        val outgoing = try {
            call.details.callDirection == Call.Details.DIRECTION_OUTGOING
        } catch (_: Exception) {
            false
        }
        if (!outgoing || job.leg != null) return false
        // After a failure only a leg that shows up shortly after (placeCall is async) is ours.
        if (job.done && SystemClock.elapsedRealtime() > job.lateLegUntil) return false
        job.leg = call
        val sim = simOf(call)
        callInfos[instanceId] = CallInfo(instanceId, handleOf(call), sim.country, sim.subId, outgoing = true, agentCallback = true)
        if (job.done) {
            // The attempt already gave up (e.g. no outgoing call within the dial timeout).
            Log.w(TAG, "add_call id=${job.id}: owner leg showed up after the attempt ended — disconnecting it")
            try {
                call.disconnect()
            } catch (e: Exception) {
                Log.w(TAG, "add_call id=${job.id}: late leg disconnect failed: ${e.message}")
            }
            return true
        }
        Log.i(
            TAG,
            "add_call id=${job.id}: owner leg added instance=$instanceId state=${stateName(call.state)} " +
                "number=${job.masked} sim_sub_id=${sim.subId ?: "?"} original_state=${stateName(job.original.state)}",
        )
        forceMuteCall(call)
        call.registerCallback(object : Call.Callback() {
            override fun onStateChanged(call: Call, state: Int) {
                Log.i(
                    TAG,
                    "add_call id=${job.id}: owner leg state -> ${stateName(state)} " +
                        "original_state=${stateName(job.original.state)} parent=${call.parent != null}",
                )
                forceMuteCall(call)
                onLegState(job, call, state)
            }

            override fun onParentChanged(call: Call, parent: Call?) {
                Log.i(TAG, "add_call id=${job.id}: owner leg parent=${parent != null}")
                if (parent != null && !job.done) onAddCallMerged(job, "owner leg joined a conference")
            }

            override fun onConferenceableCallsChanged(call: Call, conferenceableCalls: List<Call>) {
                Log.i(
                    TAG,
                    "add_call id=${job.id}: owner leg conferenceable=${conferenceableCalls.size} " +
                        "with_original=${conferenceableCalls.contains(job.original)}",
                )
            }
        })
        onLegState(job, call, call.state)
        return true
    }

    /**
     * A call the merge made (conference host or participant): mapped to the original
     * call's instance (same media session, same call_end), muted, no RINGING flow, no
     * answer gate, no AI. Merged once a conference host shows up or one of them is
     * ACTIVE on the original call's phone account.
     */
    private fun adoptContinuation(job: AddCallJob, call: Call, instanceId: Long) {
        callInstances[call] = job.originalInstance
        job.adopted.add(call)
        val details = call.details
        val host = try {
            details.hasProperty(Call.Details.PROPERTY_CONFERENCE)
        } catch (_: Exception) {
            false
        }
        val canLeaveConference = try {
            details.can(Call.Details.CAPABILITY_DISCONNECT_FROM_CONFERENCE)
        } catch (_: Exception) {
            false
        }
        val participant = call.parent != null || canLeaveConference
        val sameAccount = details.accountHandle == job.account
        val role = when {
            host -> "conference host"
            participant -> "participant"
            else -> "other"
        }
        val direction = try {
            if (details.callDirection == Call.Details.DIRECTION_OUTGOING) "out" else "in"
        } catch (_: Exception) {
            "?"
        }
        Log.i(
            TAG,
            "add_call id=${job.id}: new call during/after the merge taken as the same call role=$role " +
                "state=${stateName(call.state)} dir=$direction children=${call.children.size} same_account=$sameAccount " +
                "caps=[${capsOf(call)}] props=[${propsOf(call)}] instance=$instanceId->${job.originalInstance} (no ringing, no AI)",
        )
        forceMuteCall(call)
        val current = activeCall
        if (host) {
            job.conference = call
            selectActiveCall(call, job.originalInstance)
        } else if (current == null || current !in liveCalls) {
            selectActiveCall(call, job.originalInstance)
        }
        call.registerCallback(object : Call.Callback() {
            override fun onStateChanged(call: Call, state: Int) {
                Log.i(TAG, "add_call id=${job.id}: $role state -> ${stateName(state)} children=${call.children.size}")
                forceMuteCall(call)
                if (!job.done && state == Call.STATE_ACTIVE && sameAccount) {
                    onAddCallMerged(job, "$role ACTIVE on the original call's account")
                }
            }

            override fun onChildrenChanged(call: Call, children: List<Call>) {
                job.peakChildren = maxOf(job.peakChildren, children.size)
                Log.i(TAG, "add_call id=${job.id}: $role children=${children.size} peak=${job.peakChildren}")
                if (!job.done && children.isNotEmpty()) onAddCallMerged(job, "$role has ${children.size} children")
                if (job.merged && job.peakChildren >= 2 && children.size < 2) {
                    endRestAfterMerge(job, "conference dropped to ${children.size} participant(s)")
                }
            }

            override fun onParentChanged(call: Call, parent: Call?) {
                Log.i(TAG, "add_call id=${job.id}: $role parent=${parent != null}")
            }
        })
        // Ordinary GSM / VoLTE networks: the original call and the owner leg are already the
        // conference's children when the host shows up, so no later change reports "2". Count
        // them now, or the drop to one person after the owner hangs up would never be noticed.
        job.peakChildren = maxOf(job.peakChildren, call.children.size, call.parent?.children?.size ?: 0)
        if (!job.done) {
            when {
                host -> onAddCallMerged(job, "conference host added (PROPERTY_CONFERENCE)")
                call.children.isNotEmpty() -> onAddCallMerged(job, "$role added with ${call.children.size} children")
                call.state == Call.STATE_ACTIVE && sameAccount -> onAddCallMerged(job, "$role added ACTIVE on the original call's account")
            }
        }
    }

    /**
     * A call the conference merge made: the host, a participant of a conference, or a call
     * that is not ringing at all. A new call that rings is none of these: it stays a waiting call.
     */
    private fun isMergeMadeCall(call: Call): Boolean {
        if (call.state != Call.STATE_RINGING) return true
        val details = try {
            call.details
        } catch (_: Exception) {
            null
        }
        val host = try {
            details?.hasProperty(Call.Details.PROPERTY_CONFERENCE) == true
        } catch (_: Exception) {
            false
        }
        val participant = try {
            call.parent != null || details?.can(Call.Details.CAPABILITY_DISCONNECT_FROM_CONFERENCE) == true
        } catch (_: Exception) {
            false
        }
        return host || participant
    }

    /** Incoming and ringing while another call is up (dialing, active or on hold). */
    private fun isWaitingCall(call: Call): Boolean {
        val incoming = try {
            call.details.callDirection == Call.Details.DIRECTION_INCOMING
        } catch (_: Exception) {
            false
        }
        val others = liveCalls.filter { it !== call }.map { it.state }
        return isCallWaiting(incoming, call.state, others)
    }

    /**
     * AI mode, call waiting: reject the second call at once. Its number and SIM are only
     * read (the first call's stored number and SIM stay), it is never selected, muted or
     * armed, so the first call's media session and mute state do not change.
     */
    private fun rejectWaitingCall(call: Call, instanceId: Long) {
        val caller = handleOf(call)
        val sim = simOf(call)
        Log.i(
            TAG,
            "call waiting: reject second call instance=$instanceId caller_len=${caller.length} " +
                "sim_country=${sim.country.ifEmpty { "?" }} sim_sub_id=${sim.subId ?: "?"}",
        )
        var rejected = try {
            call.reject(false, null)
            true
        } catch (e: Exception) {
            Log.w(TAG, "reject waiting call failed: ${e.message}")
            false
        }
        if (!rejected) {
            rejected = try {
                call.disconnect()
                true
            } catch (e: Exception) {
                Log.w(TAG, "disconnect waiting call failed: ${e.message}")
                false
            }
        }
        Log.i(TAG, "call waiting rejected=$rejected instance=$instanceId")
        try {
            val i = Intent(this, CallAudioService::class.java)
                .setAction(CallAudioService.ACTION_CALL_WAITING_REJECTED)
                .putExtra(CallAudioService.EXTRA_WAITING_CALLER_ID, caller)
                .putExtra(CallAudioService.EXTRA_SIM_COUNTRY, sim.country)
                .putExtra(CallAudioService.EXTRA_SIM_SUB_ID, sim.subId ?: -1)
            startCallService(i)
        } catch (e: Exception) {
            Log.w(TAG, "call waiting report failed: ${e.message}")
        }
    }

    private fun forceMuteCall(call: Call) {
        // Normal phone mode: the owner talks on this call; never mute it.
        if (!Prefs.isAiCallEnabled(this)) return
        // A call the owner dialed by hand or took over on standalone: never mute it either.
        if (isOwnCall(call) || (BuildConfig.STANDALONE && CallAudioService.isOwnerHandlingCall())) return
        try {
            setMuted(true)
            Log.i(TAG, "InCallService.setMuted(true) state=${call.state}")
        } catch (e: Exception) {
            Log.w(TAG, "setMuted failed: ${e.message}")
        }
    }

    /** No fallback to an older call's number: blank (hidden number) stays blank. */
    private fun ensureArmed(callerId: String, instanceId: Long) {
        if (!Prefs.isAiCallEnabled(this)) return
        try {
            val i = Intent(this, CallAudioService::class.java)
                .setAction(CallAudioService.ACTION_START)
                .putExtra(CallAudioService.EXTRA_CALL_INSTANCE_ID, instanceId)
            val id = callerId.trim()
            if (id.isNotBlank()) {
                i.putExtra(CallAudioService.EXTRA_CALLER_ID, id)
            }
            startCallService(i)
        } catch (e: Exception) {
            Log.w(TAG, "ensureArmed failed: ${e.message}")
        }
    }

    private fun signalCallRinging(callerId: String?, instanceId: Long) {
        startCallAudioService(CallAudioService.ACTION_CALL_RINGING, callerId, instanceId)
    }

    private fun signalCallActive(callerId: String?, instanceId: Long) {
        startCallAudioService(CallAudioService.ACTION_CALL_ACTIVE, callerId, instanceId)
    }

    private fun signalCallEnded(instanceId: Long) {
        startCallAudioService(CallAudioService.ACTION_CALL_ENDED, null, instanceId)
    }

    /**
     * Standalone: watch ringing call [instanceId] until someone has it. A normal phone
     * rings for the owner at once; in AI mode the call service gets
     * [RingHandoffRules.CLAIM_TIMEOUT_MS] to take it, and the owner gets it when it does
     * not (the service is not running, or it did not see the ring). Once per call.
     */
    private fun watchRing(callerId: String, instanceId: Long) {
        if (!BuildConfig.STANDALONE || instanceId == NO_CALL_INSTANCE) return
        if (ringWatch.containsKey(instanceId)) return
        ringWatch[instanceId] = SystemClock.elapsedRealtime()
        lookAtRing(instanceId, callerId)
    }

    private fun lookAtRing(instanceId: Long, callerIdAtRing: String) {
        val since = ringWatch[instanceId] ?: return
        val waited = SystemClock.elapsedRealtime() - since
        val call = liveCalls.firstOrNull { callInstances[it] == instanceId }
        val aiMode = Prefs.isAiCallEnabled(this)
        val next = RingHandoffRules.next(
            stillRinging = call != null && isRingingIncoming(call),
            aiMode = aiMode,
            serviceTookIt = CallAudioService.isRingTakenByService(),
            ownerHasIt = OwnerRing.isHandedToOwner() || CallAudioService.isOwnerHandlingCall(),
            waitedMs = waited,
        )
        when (next) {
            RingHandoffRules.Next.DONE -> ringWatch.remove(instanceId)
            RingHandoffRules.Next.WAIT -> ringHandler.postDelayed(
                { lookAtRing(instanceId, callerIdAtRing) },
                RingHandoffRules.nextLookInMs(waited),
            )
            RingHandoffRules.Next.HAND_TO_OWNER -> {
                ringWatch.remove(instanceId)
                val caller = call?.let { refreshCallerId(it, instanceId) } ?: callerIdAtRing
                val why = when {
                    !aiMode -> "normal phone"
                    CallAudioService.isRunning() -> "the call service did not take the call in ${waited}ms"
                    else -> "the call service is not running"
                }
                OwnerRing.handToOwner(this, instanceId, caller, aiMissed = aiMode, why = why)
            }
        }
    }

    private fun startCallAudioService(action: String, callerId: String?, instanceId: Long) {
        if (!Prefs.isAiCallEnabled(this)) return
        try {
            val i = Intent(this, CallAudioService::class.java).setAction(action)
                .putExtra(CallAudioService.EXTRA_CALL_INSTANCE_ID, instanceId)
            val id = callerId?.trim().orEmpty()
            if (id.isNotBlank()) i.putExtra(CallAudioService.EXTRA_CALLER_ID, id)
            startCallService(i)
        } catch (e: Exception) {
            Log.w(TAG, "signal $action failed: ${e.message}")
        }
    }

    private fun startCallService(i: Intent) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startForegroundService(i)
        } else {
            startService(i)
        }
    }

    /**
     * A new call: drop the previous call's number and SIM, then keep this call's. The
     * stored copy ([Prefs]) follows the selected call only, so a call that is not
     * selected cannot overwrite the number of the call that is up.
     */
    private fun stashCallInfo(
        call: Call,
        instanceId: Long,
        outgoing: Boolean,
        agentCallback: Boolean,
        ownersOnly: Boolean,
    ): CallInfo {
        val caller = handleOf(call)
        val sim = simOf(call)
        val info = CallInfo(instanceId, caller, sim.country, sim.subId, outgoing, agentCallback, ownersOnly)
        callInfos[instanceId] = info
        if (activeCallInstance.get() == instanceId) {
            Prefs.clearLastCallInfo(this)
            if (caller.isNotEmpty()) Prefs.setLastCallerId(this, caller)
            Prefs.setLastSimCountry(this, sim.country)
            Prefs.setLastSimSubId(this, sim.subId)
        }
        return info
    }

    /** The number can arrive after onCallAdded; keep the latest non-empty one. */
    private fun refreshCallerId(call: Call, instanceId: Long): String {
        val known = callInfos[instanceId]
        val handle = handleOf(call)
        if (handle.isEmpty() || known == null || handle == known.callerId) {
            return known?.callerId ?: handle
        }
        callInfos[instanceId] = known.copy(callerId = handle)
        if (activeCallInstance.get() == instanceId) Prefs.setLastCallerId(this, handle)
        Log.i(TAG, "caller_id now known instance=$instanceId len=${handle.length}")
        return handle
    }

    /** Contract B: how call [instanceId] ended, kept for its `call_end` ([disconnectCauseFor]). */
    private fun noteDisconnectCause(call: Call, instanceId: Long) {
        if (instanceId == NO_CALL_INSTANCE) return
        val name = try {
            CallSafety.disconnectCauseName(call.details?.disconnectCause?.code)
        } catch (_: Exception) {
            null
        } ?: return
        disconnectCauses[instanceId] = name
        lastDisconnectCause = name
        lastDisconnectAt = SystemClock.elapsedRealtime()
        // Only the last few calls are of interest.
        while (disconnectCauses.size > MAX_DISCONNECT_CAUSES) {
            disconnectCauses.keys.minOrNull()?.let { disconnectCauses.remove(it) } ?: break
        }
    }

    private fun handleOf(call: Call): String = try {
        call.details?.handle?.schemeSpecificPart?.trim().orEmpty()
    } catch (e: Exception) {
        Log.w(TAG, "caller id lookup failed: ${e.message}")
        ""
    }

    /** Which SIM the call uses: country (see [Prefs.lastSimCountry]) and subscription id. */
    private fun simOf(call: Call): SimInfo {
        // Before Android 11 there is no PhoneAccountHandle → subscription lookup: unknown.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return SimInfo("", null)
        return try {
            val handle = call.details?.accountHandle ?: return SimInfo("", null)
            val tm = getSystemService(TelephonyManager::class.java) ?: return SimInfo("", null)
            val subId = tm.getSubscriptionId(handle)
            if (!SubscriptionManager.isValidSubscriptionId(subId)) return SimInfo("", null)
            val iso = tm.createForSubscriptionId(subId).simCountryIso.orEmpty().trim().lowercase()
            SimInfo(iso, subId)
        } catch (e: Exception) {
            Log.w(TAG, "sim lookup failed: ${e.message}")
            SimInfo("", null)
        }
    }

    companion object {
        private const val TAG = "SilentInCall"

        @Volatile
        private var activeCall: Call? = null

        private const val NO_CALL_INSTANCE = 0L
        private val nextCallInstance = AtomicLong(NO_CALL_INSTANCE)
        private val activeCallInstance = AtomicLong(NO_CALL_INSTANCE)

        @Volatile
        private var activeService: SilentInCallService? = null

        private val liveCalls = ConcurrentHashMap.newKeySet<Call>()
        private val callInstances = ConcurrentHashMap<Call, Long>()
        /** Number and SIM per call instance (instance ids grow with every call). */
        private val callInfos = ConcurrentHashMap<Long, CallInfo>()

        /** Contract B: Telecom's disconnect cause name of the last few calls, by instance. */
        private val disconnectCauses = ConcurrentHashMap<Long, String>()
        private const val MAX_DISCONNECT_CAUSES = 8
        @Volatile
        private var lastDisconnectCause: String? = null
        @Volatile
        private var lastDisconnectAt = 0L
        /** A cause without an instance belongs to the call that ended within this time. */
        private const val RECENT_DISCONNECT_MS = 3_000L

        /**
         * How call [instanceId] ended (`LOCAL`, `REMOTE`, …), null while not known. For
         * instance 0 (not bound), the call that ended in the last few seconds.
         */
        fun disconnectCauseFor(instanceId: Long): String? {
            if (instanceId != NO_CALL_INSTANCE) return disconnectCauses[instanceId]
            val at = lastDisconnectAt
            return lastDisconnectCause.takeIf { at > 0L && SystemClock.elapsedRealtime() - at < RECENT_DISCONNECT_MS }
        }

        /** The ringing call is an emergency service calling back: the AI never answers or declines it. */
        fun ringingCallIsOwnersOnly(): Boolean {
            if (activeService == null) return false
            return liveCalls.any { isRingingIncoming(it) && isOwnersOnly(it) }
        }

        /** An emergency call (dialed, or calling back) is on: never the AI's. */
        fun isOwnersOnlyCallUp(): Boolean {
            if (activeService == null) return false
            return liveCalls.any {
                it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING && isOwnersOnly(it)
            }
        }

        private fun isOwnersOnly(call: Call): Boolean {
            val id = callInstances[call] ?: return false
            return callInfos[id]?.ownersOnly == true
        }

        /**
         * Which call this is, the same after a restart of the app (Telecom keeps the call):
         * when Telecom made it, and its direction. No number. Null when not known.
         */
        fun callKeyOf(call: Call): String? = try {
            val d = call.details
            val created = d.creationTimeMillis
            if (created <= 0L) {
                null
            } else {
                val dir = if (d.callDirection == Call.Details.DIRECTION_OUTGOING) "out" else "in"
                "$created:$dir"
            }
        } catch (_: Exception) {
            null
        }

        /** [callKeyOf] the call that is up (or rings) now; null when there is none. */
        fun currentCallKey(): String? {
            if (activeService == null) return null
            val call = activeCall?.takeIf { it in liveCalls } ?: preferredLiveCall() ?: return null
            return callKeyOf(call)
        }

        private fun callOf(instanceId: Long): Call? =
            if (instanceId == NO_CALL_INSTANCE) null else liveCalls.firstOrNull { callInstances[it] == instanceId }

        /** The instance of the call that rings now (0 = none, or not known yet). */
        fun ringingCallInstanceId(): Long {
            if (activeService == null) return NO_CALL_INSTANCE
            val call = ringingCall() ?: return NO_CALL_INSTANCE
            return callInstances[call] ?: NO_CALL_INSTANCE
        }

        /**
         * Every incoming call that rings now (also next to a call that is up) and was
         * stored when it was added. Empty without the in-call service.
         */
        fun ringingIncomingCalls(): List<CallInfo> {
            if (activeService == null) return emptyList()
            return liveCalls.filter(::isRingingIncoming).mapNotNull { call ->
                callInstances[call]?.let { callInfos[it] }
            }
        }

        /**
         * The only call that rings now is call [instanceId], so a key press that answers
         * "the ringing call" reaches that call. Null without the in-call service.
         */
        fun isOnlyRingingCall(instanceId: Long): Boolean? {
            if (activeService == null) return null
            if (instanceId == NO_CALL_INSTANCE) return false
            val ringing = liveCalls.filter(::isRingingIncoming).map { callInstances[it] ?: NO_CALL_INSTANCE }
            return ringing == listOf(instanceId)
        }

        /** Call [instanceId] still rings. Null without the in-call service (nothing known). */
        fun isRingingInstance(instanceId: Long): Boolean? {
            if (activeService == null) return null
            val call = callOf(instanceId) ?: return false
            return isRingingIncoming(call)
        }

        /** Whitelist urgent call: the second call to the owner and how far it got (main thread). */
        private class AddCallJob(
            val id: String,
            val masked: String,
            val original: Call,
            val originalInstance: Long,
            val account: PhoneAccountHandle,
            val report: (String, String) -> Unit,
        ) {
            var leg: Call? = null
            var conference: Call? = null
            var dialingReported = false
            var answered = false
            var mergeAttempts = 0
            @Volatile var done = false
            @Volatile var merged = false
            var failReported = false
            /** Failed before the owner leg showed up: until then a new outgoing call is that leg. */
            var lateLegUntil = 0L
            /** Most children the merged conference had (2 = caller and owner both on it). */
            var peakChildren = 0
            /** Calls the merge made (conference host, participants): the same call going on. */
            val adopted: MutableSet<Call> = java.util.Collections.newSetFromMap(ConcurrentHashMap<Call, Boolean>())

            /** Merge requested and not settled, or merged: new calls are this call going on. */
            fun continuesCall(): Boolean = (mergeAttempts > 0 && !done) || merged
        }

        @Volatile
        private var addJob: AddCallJob? = null
        private val addCallHandler = Handler(Looper.getMainLooper())
        private const val ADD_CALL_DIAL_TIMEOUT_MS = 10_000L
        private const val ADD_CALL_MERGE_RETRY_MS = 3_000L
        private const val ADD_CALL_UNHOLD_TRIES = 8
        private const val ADD_CALL_UNHOLD_EVERY_MS = 1_000L
        private const val ADD_CALL_REST_CHECK_MS = 1_500L
        /** After the conference request: removed calls and new calls are the merge at work. */
        private const val ADD_CALL_MERGE_WINDOW_MS = 15_000L

        /** Only the last four digits go to the log. */
        fun maskNumber(number: String): String = "***" + number.filter { it.isDigit() }.takeLast(4)

        /**
         * A whitelist urgent call is dialing the owner, or the owner is merged in: the
         * agent's hangup must not end the caller's call now.
         */
        fun isAddCallActiveOrMerged(): Boolean {
            val job = addJob ?: return false
            return !job.done || job.merged
        }

        /**
         * Agent `add_call_abort` (no final result in time, main thread): end the owner leg
         * and take the caller's call off hold; merged already: say so again.
         */
        fun abortAddCall(id: String) {
            val job = addJob
            if (job == null || job.id != id) {
                Log.i(TAG, "add_call_abort id=$id: no such add_call (current=${job?.id ?: "none"})")
                return
            }
            when {
                job.merged -> {
                    Log.i(TAG, "add_call_abort id=$id: already merged — reporting merged again")
                    job.report("merged", "")
                }
                !job.done -> {
                    Log.w(TAG, "add_call_abort id=$id: agent gave up — ending the owner leg, taking the call off hold")
                    failAddCall(job, "aborted")
                }
                else -> Log.i(TAG, "add_call_abort id=$id: already ended (failed, reported=${job.failReported})")
            }
        }

        private fun capsOf(call: Call): String = try {
            Call.Details.capabilitiesToString(call.details.callCapabilities)
        } catch (_: Exception) {
            "?"
        }

        private fun propsOf(call: Call): String = try {
            Call.Details.propertiesToString(call.details.callProperties)
        } catch (_: Exception) {
            "?"
        }

        private fun stateName(state: Int): String = when (state) {
            Call.STATE_NEW -> "NEW"
            Call.STATE_DIALING -> "DIALING"
            Call.STATE_RINGING -> "RINGING"
            Call.STATE_HOLDING -> "HOLDING"
            Call.STATE_ACTIVE -> "ACTIVE"
            Call.STATE_DISCONNECTED -> "DISCONNECTED"
            Call.STATE_SELECT_PHONE_ACCOUNT -> "SELECT_PHONE_ACCOUNT"
            Call.STATE_CONNECTING -> "CONNECTING"
            Call.STATE_DISCONNECTING -> "DISCONNECTING"
            Call.STATE_PULLING_CALL -> "PULLING_CALL"
            else -> "STATE_$state"
        }

        /**
         * Agent `add_call` (main thread): put the active call on hold by dialing [number]
         * from the same phone account (same SIM), then merge once the owner answers.
         * [report] gets dialing / active / merged / failed(reason). The original call is
         * never disconnected here: without hold support nothing is dialed at all.
         */
        fun startAddCall(
            context: Context,
            id: String,
            number: String,
            answerTimeoutMs: Long,
            report: (String, String) -> Unit,
        ) {
            val masked = maskNumber(number)
            // Never dial service codes (* #) or emergency / short numbers.
            if (number.contains('*') || number.contains('#') || number.count { it.isDigit() } <= 3) {
                Log.w(TAG, "add_call id=$id: number $masked refused (service code or too short) — not dialing")
                report("failed", "bad_number")
                return
            }
            val svc = activeService
            if (svc == null) {
                Log.w(TAG, "add_call id=$id: InCallService not bound")
                report("failed", "no_incall_service")
                return
            }
            addJob?.let {
                if (!it.done) {
                    Log.w(TAG, "add_call id=$id: add_call ${it.id} still running")
                    report("failed", "busy")
                    return
                }
            }
            val original = activeCall
            val originalInstance = activeCallInstance.get()
            if (original == null || original !in liveCalls || original.state != Call.STATE_ACTIVE) {
                Log.w(TAG, "add_call id=$id: no active call to put on hold state=${original?.let { stateName(it.state) }}")
                report("failed", "no_active_call")
                return
            }
            val canAdd = try {
                svc.canAddCall()
            } catch (_: Exception) {
                false
            }
            Log.i(
                TAG,
                "add_call id=$id number=$masked original instance=$originalInstance caps=[${capsOf(original)}] " +
                    "props=[${propsOf(original)}] can_add_call=$canAdd live_calls=${liveCalls.size}",
            )
            if (!canAdd) {
                Log.w(TAG, "add_call id=$id: Telecom says no call can be added now — not dialing")
                report("failed", "cannot_add_call")
                return
            }
            if (!original.details.can(Call.Details.CAPABILITY_HOLD)) {
                Log.w(TAG, "add_call id=$id: original call has no CAPABILITY_HOLD — not dialing (it could drop the call)")
                report("failed", "cannot_hold")
                return
            }
            val account = original.details.accountHandle
            if (account == null) {
                Log.w(TAG, "add_call id=$id: original call has no phone account — not dialing")
                report("failed", "no_account")
                return
            }
            val telecom = context.getSystemService(TelecomManager::class.java)
            if (telecom == null) {
                report("failed", "no_telecom")
                return
            }
            val job = AddCallJob(id, masked, original, originalInstance, account, report)
            addJob = job
            try {
                val extras = Bundle()
                extras.putParcelable(TelecomManager.EXTRA_PHONE_ACCOUNT_HANDLE, account)
                telecom.placeCall(Uri.fromParts("tel", number, null), extras)
                Log.i(TAG, "add_call id=$id: placeCall issued on the original call's phone account (same SIM)")
            } catch (e: SecurityException) {
                Log.w(TAG, "add_call id=$id: placeCall denied: ${e.message}")
                failAddCall(job, "dial_denied")
                return
            } catch (e: Exception) {
                Log.w(TAG, "add_call id=$id: placeCall failed: ${e.message}")
                failAddCall(job, "dial_failed")
                return
            }
            addCallHandler.postDelayed({
                if (!job.done && job.leg == null) {
                    Log.w(TAG, "add_call id=$id: no outgoing call appeared within ${ADD_CALL_DIAL_TIMEOUT_MS}ms")
                    failAddCall(job, "not_dialed")
                }
            }, ADD_CALL_DIAL_TIMEOUT_MS)
            addCallHandler.postDelayed({
                if (!job.done && !job.answered) {
                    Log.w(TAG, "add_call id=$id: owner did not answer within ${answerTimeoutMs}ms")
                    failAddCall(job, "no_answer")
                }
            }, answerTimeoutMs)
        }

        private fun onLegState(job: AddCallJob, leg: Call, state: Int) {
            if (job.done) return
            when (state) {
                Call.STATE_SELECT_PHONE_ACCOUNT -> {
                    Log.i(TAG, "add_call id=${job.id}: Telecom asks for a SIM — choosing the original call's")
                    try {
                        leg.phoneAccountSelected(job.account, false)
                    } catch (e: Exception) {
                        Log.w(TAG, "add_call id=${job.id}: phoneAccountSelected failed: ${e.message}")
                    }
                }
                Call.STATE_NEW, Call.STATE_CONNECTING, Call.STATE_DIALING -> {
                    if (!job.dialingReported) {
                        job.dialingReported = true
                        job.report("dialing", "")
                    }
                }
                Call.STATE_ACTIVE -> {
                    if (!job.answered) {
                        job.answered = true
                        Log.i(TAG, "add_call id=${job.id}: owner answered — merging shortly")
                        job.report("active", "")
                        addCallHandler.postDelayed({ tryMerge(job) }, 600)
                    }
                }
                Call.STATE_DISCONNECTED -> onLegGone(job, leg)
            }
        }

        private fun legEndReason(leg: Call): String {
            val code = try {
                leg.details.disconnectCause?.code
            } catch (_: Exception) {
                null
            }
            return when (code) {
                DisconnectCause.BUSY -> "busy"
                DisconnectCause.REJECTED -> "rejected"
                DisconnectCause.ERROR -> "dial_error"
                DisconnectCause.REMOTE -> "owner_hung_up"
                DisconnectCause.RESTRICTED -> "restricted"
                else -> "leg_ended"
            }
        }

        private fun onLegGone(job: AddCallJob, leg: Call) {
            val reason = legEndReason(leg)
            if (job.mergeAttempts > 0) {
                // An IMS merge ends both calls and goes on in new ones (Pixel 9 / Tello:
                // cause REMOTE, ImsReasonInfo 510 / 108). Decided when the merge window ends.
                Log.i(
                    TAG,
                    "add_call id=${job.id}: owner leg ended during the merge cause=$reason — not a failure, " +
                        "waiting for the conference (merge window)",
                )
                return
            }
            Log.w(TAG, "add_call id=${job.id}: owner leg ended before a merge cause=$reason")
            failAddCall(job, reason)
        }

        private fun findConference(job: AddCallJob): Call? =
            job.conference?.takeIf { it in liveCalls }
                ?: job.original.parent?.takeIf { it in liveCalls }
                ?: job.adopted.firstOrNull { it in liveCalls && it.children.isNotEmpty() }
                ?: liveCalls.firstOrNull {
                    it.state == Call.STATE_ACTIVE &&
                        try {
                            it.details.hasProperty(Call.Details.PROPERTY_CONFERENCE)
                        } catch (_: Exception) {
                            false
                        }
                }

        /**
         * Merge as the stock dialer does: the active call (the owner leg) conferences a
         * call from its conferenceable list, else MERGE_CONFERENCE (CDMA / some IMS).
         * A second try uses the next way; no conference in time fails the attempt.
         */
        private fun tryMerge(job: AddCallJob) {
            if (job.done) return
            val leg = job.leg
            if (leg == null || leg !in liveCalls) {
                failAddCall(job, "leg_ended")
                return
            }
            val orig = job.original
            if (orig.parent != null || leg.parent != null || findConference(job) != null) {
                onAddCallMerged(job, "already in a conference")
                return
            }
            job.mergeAttempts++
            val legConf = leg.conferenceableCalls
            val origConf = orig.conferenceableCalls
            Log.i(
                TAG,
                "add_call id=${job.id}: merge attempt=${job.mergeAttempts} " +
                    "leg state=${stateName(leg.state)} caps=[${capsOf(leg)}] conferenceable=${legConf.size} has_original=${legConf.contains(orig)} | " +
                    "original state=${stateName(orig.state)} caps=[${capsOf(orig)}] conferenceable=${origConf.size} has_leg=${origConf.contains(leg)}",
            )
            val first = job.mergeAttempts == 1
            val how = try {
                when {
                    first && legConf.contains(orig) -> {
                        leg.conference(orig)
                        "leg.conference(original)"
                    }
                    first && origConf.contains(leg) -> {
                        orig.conference(leg)
                        "original.conference(leg)"
                    }
                    leg.details.can(Call.Details.CAPABILITY_MERGE_CONFERENCE) -> {
                        leg.mergeConference()
                        "leg.mergeConference()"
                    }
                    orig.details.can(Call.Details.CAPABILITY_MERGE_CONFERENCE) -> {
                        orig.mergeConference()
                        "original.mergeConference()"
                    }
                    first -> {
                        leg.conference(orig)
                        "leg.conference(original) without conferenceable list or MERGE_CONFERENCE"
                    }
                    else -> {
                        orig.conference(leg)
                        "original.conference(leg) without conferenceable list or MERGE_CONFERENCE"
                    }
                }
            } catch (e: Exception) {
                "error ${e.message}"
            }
            Log.i(TAG, "add_call id=${job.id}: merge requested via $how")
            if (job.mergeAttempts == 1) {
                addCallHandler.postDelayed({ mergeWindowEnded(job) }, ADD_CALL_MERGE_WINDOW_MS)
                // A second try only while nothing moved (both calls up, no new calls yet).
                addCallHandler.postDelayed({
                    val legUp = job.leg?.let { it in liveCalls } == true
                    if (!job.done && job.adopted.isEmpty() && job.original in liveCalls && legUp) tryMerge(job)
                }, ADD_CALL_MERGE_RETRY_MS)
            }
        }

        /**
         * The merge window is over without a clear merge signal: judged by what is still up.
         * Only "nothing left" counts as the caller gone.
         */
        private fun mergeWindowEnded(job: AddCallJob) {
            if (job.done) return
            val live = liveCalls.filter { it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING }
            val origUp = job.original in live
            val legUp = job.leg?.let { it in live } == true
            val madeUp = job.adopted.count { it in live }
            Log.i(
                TAG,
                "add_call id=${job.id}: merge window over live=${live.size} original_up=$origUp leg_up=$legUp merge_calls_up=$madeUp",
            )
            when {
                live.isEmpty() -> failAddCall(job, "caller_left")
                madeUp > 0 && !origUp -> onAddCallMerged(job, "merge window over: only calls the merge made are up ($madeUp)")
                origUp && legUp -> failAddCall(job, "merge_failed")
                origUp -> failAddCall(job, "leg_ended")
                legUp -> failAddCall(job, "caller_left")
                else -> onAddCallMerged(job, "merge window over: ${live.size} call(s) still up")
            }
        }

        private fun onAddCallMerged(job: AddCallJob, why: String) {
            if (job.done) return
            job.done = true
            job.merged = true
            addCallHandler.removeCallbacksAndMessages(null)
            Log.i(TAG, "add_call id=${job.id}: MERGED ($why) — the AI leaves, the call stays up")
            job.report("merged", "")
        }

        /** End the owner leg, take the original call off hold, then report the failure. */
        private fun failAddCall(job: AddCallJob, reason: String) {
            if (job.done) return
            job.done = true
            addCallHandler.removeCallbacksAndMessages(null)
            val leg = job.leg
            if (leg == null) job.lateLegUntil = SystemClock.elapsedRealtime() + 15_000L
            Log.w(
                TAG,
                "add_call id=${job.id}: FAILED reason=$reason leg_state=${leg?.let { stateName(it.state) } ?: "none"} " +
                    "original_state=${stateName(job.original.state)}",
            )
            if (leg != null && leg.state != Call.STATE_DISCONNECTED && leg.state != Call.STATE_DISCONNECTING) {
                try {
                    leg.disconnect()
                    Log.i(TAG, "add_call id=${job.id}: owner leg disconnected")
                } catch (e: Exception) {
                    Log.w(TAG, "add_call id=${job.id}: owner leg disconnect failed: ${e.message}")
                }
            }
            if (job.original !in liveCalls) {
                reportFailed(job, reason)
                return
            }
            addCallHandler.postDelayed({ restoreOriginal(job, reason, 1) }, 500)
        }

        /**
         * Failed only once the caller's call is ACTIVE again (the AI would otherwise talk
         * into a held call): unhold every second, at most [ADD_CALL_UNHOLD_TRIES] times,
         * then report `unhold_failed` (the agent alerts the owner, the AI stays quiet).
         */
        private fun restoreOriginal(job: AddCallJob, reason: String, attempt: Int) {
            val orig = job.original
            if (orig !in liveCalls) {
                Log.w(TAG, "add_call id=${job.id}: original call is gone")
                reportFailed(job, "caller_left")
                return
            }
            val state = orig.state
            if (state == Call.STATE_ACTIVE) {
                Log.i(TAG, "add_call id=${job.id}: original call active again (attempt=$attempt) — reporting failed reason=$reason")
                reportFailed(job, reason)
                return
            }
            if (attempt > ADD_CALL_UNHOLD_TRIES) {
                Log.w(TAG, "add_call id=${job.id}: original still ${stateName(state)} after $ADD_CALL_UNHOLD_TRIES unhold tries — unhold_failed")
                reportFailed(job, "unhold_failed")
                return
            }
            if (state == Call.STATE_HOLDING) {
                try {
                    orig.unhold()
                    Log.i(TAG, "add_call id=${job.id}: unhold original attempt=$attempt")
                } catch (e: Exception) {
                    Log.w(TAG, "add_call id=${job.id}: unhold failed attempt=$attempt: ${e.message}")
                }
            } else {
                Log.i(TAG, "add_call id=${job.id}: original state=${stateName(state)} attempt=$attempt")
            }
            addCallHandler.postDelayed({ restoreOriginal(job, reason, attempt + 1) }, ADD_CALL_UNHOLD_EVERY_MS)
        }

        private fun reportFailed(job: AddCallJob, reason: String) {
            if (job.failReported) return
            job.failReported = true
            job.report("failed", reason)
        }

        /** A call left while an add_call runs or after it merged. */
        private fun onAddCallRemoved(job: AddCallJob, call: Call) {
            if (!job.done) {
                if (call === job.original) {
                    if (job.mergeAttempts > 0) {
                        val reason = try {
                            call.details.disconnectCause?.reason.orEmpty()
                        } catch (_: Exception) {
                            ""
                        }
                        Log.i(
                            TAG,
                            "add_call id=${job.id}: original call removed during the merge cause=${legEndReason(call)} " +
                                "reason=${reason.ifEmpty { "-" }} — not caller_left, waiting for the conference",
                        )
                        return
                    }
                    Log.w(TAG, "add_call id=${job.id}: caller hung up while the owner was dialed")
                    failAddCall(job, "caller_left")
                }
                return
            }
            if (job.merged) {
                // The original call and the owner leg end as part of the merge: not a leave.
                // Who left is read from the calls the merge made (and the host's children).
                if (call in job.adopted) {
                    val which = if (call === job.conference) "conference host" else "participant"
                    Log.i(TAG, "add_call id=${job.id}: after the merge the $which call was removed cause=${legEndReason(call)}")
                    endRestAfterMerge(job, "$which left (${legEndReason(call)})")
                } else {
                    Log.i(TAG, "add_call id=${job.id}: after the merge a pre-merge call was removed (part of the merge) cause=${legEndReason(call)}")
                }
            }
            if (liveCalls.isEmpty() && addJob === job) addJob = null
        }

        /**
         * After the merge one side left: the AI has left the call already, so whoever is
         * still on would wait on an empty line. End what is left — the only case where
         * the phone ends a call by itself. A conference still holding two people is kept.
         */
        private fun endRestAfterMerge(job: AddCallJob, why: String) {
            addCallHandler.postDelayed({
                val rest = liveCalls.filter { it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING }
                if (rest.isEmpty()) return@postDelayed
                val conf = findConference(job)
                // A live conference that never listed its people (some IMS) cannot be
                // judged: it is kept rather than ended by a guess.
                if (conf != null && (conf.children.size >= 2 || job.peakChildren == 0)) {
                    Log.i(
                        TAG,
                        "add_call id=${job.id}: $why but the conference is still up children=${conf.children.size} " +
                            "peak=${job.peakChildren} — keeping it",
                    )
                    return@postDelayed
                }
                Log.i(TAG, "add_call id=${job.id}: after the merge the $why — the AI has left, ending the rest (${rest.size}) so nobody waits on an empty line")
                for (c in rest) {
                    try {
                        c.disconnect()
                    } catch (e: Exception) {
                        Log.w(TAG, "add_call id=${job.id}: disconnect after merge failed: ${e.message}")
                    }
                }
            }, ADD_CALL_REST_CHECK_MS)
        }


        /**
         * Call waiting: an incoming call rings (or is new) while another call is dialing,
         * connecting, active or on hold.
         */
        internal fun isCallWaiting(incoming: Boolean, state: Int, otherCallStates: Collection<Int>): Boolean =
            incoming &&
                (state == Call.STATE_RINGING || state == Call.STATE_NEW) &&
                otherCallStates.any(::isEstablishedState)

        /** Null means InCallService is unavailable, so callers must act conservatively. */
        fun hasEstablishedCall(): Boolean? {
            if (activeService == null) return null
            return liveCalls.any(::isEstablishedCall)
        }

        /** Null means the InCall service is unavailable; false means the ID is stale. */
        fun isLiveCallInstance(instanceId: Long): Boolean? {
            if (activeService == null) return null
            return instanceId != NO_CALL_INSTANCE && callInstances.containsValue(instanceId)
        }

        /**
         * True when the live call was dialed by hand on this phone; false for an incoming
         * call or an agent callback. Null when InCallService is not bound or has not
         * stored the call yet (caller must stay conservative).
         */
        fun isOwnCallUp(): Boolean? {
            if (activeService == null) return null
            val call = preferredLiveCall() ?: return null
            val id = callInstances[call] ?: return null
            return callInfos[id]?.ownCall
        }

        /** Call [instanceId] was dialed by hand on this phone (false when unknown). */
        fun isOwnCallInstance(instanceId: Long): Boolean =
            activeService != null && callInfos[instanceId]?.ownCall == true

        /** A call the owner dialed by hand is up: nothing may mute the phone now. */
        fun isOwnCallInProgress(): Boolean {
            if (activeService == null) return false
            return liveCalls.any {
                it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING && isOwnCall(it)
            }
        }

        /**
         * Number and SIM of call [instanceId] (of the selected call for 0). Null without
         * InCallService or before onCallAdded stored it.
         */
        fun callInfo(instanceId: Long): CallInfo? {
            if (activeService == null) return null
            val id = if (instanceId != NO_CALL_INSTANCE) instanceId else activeCallInstance.get()
            return if (id == NO_CALL_INSTANCE) null else callInfos[id]
        }

        /**
         * The ringing call CallAudioService is about to report, once onCallAdded stored
         * its number and SIM. Null while that has not happened yet, and for call waiting.
         */
        fun ringingCallInfo(): CallInfo? {
            if (activeService == null) return null
            if (liveCalls.any(::isEstablishedCall)) return null
            val call = ringingCall() ?: return null
            val id = callInstances[call] ?: return null
            return callInfos[id]
        }

        /**
         * A call is up with the other side on the line (ACTIVE or on hold), not still
         * dialing or connecting. False without InCallService.
         */
        fun hasAnsweredCall(): Boolean {
            if (activeService == null) return false
            return liveCalls.any { it.state == Call.STATE_ACTIVE || it.state == Call.STATE_HOLDING }
        }

        fun currentActiveCallInstanceId(): Long =
            if (activeService == null) NO_CALL_INSTANCE else activeCallInstance.get()

        fun hasRingingCall(): Boolean = activeService != null && ringingCall() != null

        /**
         * Telecom has a call that is not ending (ringing, dialing, or up). False without
         * InCallService and while it is bound but no call has been added yet.
         */
        fun hasLiveCalls(): Boolean {
            if (activeService == null) return false
            return liveCalls.any { it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING }
        }

        fun hasRingingOrLiveAiCall(): Boolean {
            if (activeService == null) return false
            if (BuildConfig.STANDALONE && CallAudioService.isOwnerHandlingCall()) return false
            return liveCalls.any {
                it.state != Call.STATE_DISCONNECTED &&
                    it.state != Call.STATE_DISCONNECTING &&
                    !isOwnCall(it)
            }
        }

        /**
         * Aggregate Telecom state observed directly by [SilentInCallService], covering
         * VoWiFi / secondary eSIM calls where `TelephonyManager.callState` can lag or
         * remain `CALL_STATE_IDLE`. Null when [SilentInCallService] is not currently bound.
         */
        fun effectiveTelecomCallState(): Int? {
            if (activeService == null) return null
            return when {
                liveCalls.any(::isEstablishedCall) -> TelephonyManager.CALL_STATE_OFFHOOK
                ringingCall() != null -> TelephonyManager.CALL_STATE_RINGING
                else -> TelephonyManager.CALL_STATE_IDLE
            }
        }

        private fun ringingCall(): Call? =
            if (!BuildConfig.STANDALONE) {
                // Bridge: only RINGING, as before.
                activeCall?.takeIf { it in liveCalls && it.state == Call.STATE_RINGING }
                    ?: liveCalls.firstOrNull { it.state == Call.STATE_RINGING }
            } else {
                activeCall?.takeIf { it in liveCalls && isRingingIncoming(it) }
                    ?: liveCalls.firstOrNull(::isRingingIncoming)
            }

        /**
         * A call that rings on this phone. NEW counts only for an incoming call: a call
         * the owner or the agent dials starts in NEW too, and must never be answered or
         * reported as a ring.
         */
        private fun isRingingIncoming(call: Call): Boolean =
            when (call.state) {
                Call.STATE_RINGING -> true
                Call.STATE_NEW -> isIncomingDirection(call)
                else -> false
            }

        private fun isIncomingDirection(call: Call): Boolean =
            try {
                call.details.callDirection == Call.Details.DIRECTION_INCOMING
            } catch (_: Exception) {
                false
            }

        private fun selectActiveCall(call: Call, instanceId: Long) {
            if (instanceId == NO_CALL_INSTANCE || call !in liveCalls) return
            activeCall = call
            while (true) {
                val current = activeCallInstance.get()
                if (current == instanceId || activeCallInstance.compareAndSet(current, instanceId)) return
            }
        }

        private fun preferredLiveCall(): Call? =
            liveCalls.firstOrNull(::isEstablishedCall)
                ?: liveCalls.firstOrNull { it.state == Call.STATE_RINGING || it.state == Call.STATE_NEW }
                ?: liveCalls.firstOrNull()

        private fun isEstablishedCall(call: Call): Boolean = isEstablishedState(call.state)

        private fun isEstablishedState(state: Int): Boolean =
            when (state) {
                Call.STATE_ACTIVE,
                Call.STATE_HOLDING,
                Call.STATE_CONNECTING,
                Call.STATE_DIALING,
                -> true
                else -> false
            }

        /**
         * Dialed on this phone by the owner, as stored when the call was added (not a
         * `place_call` from the agent). A call without stored info is not treated as one,
         * so it stays muted.
         */
        private fun isOwnCall(call: Call): Boolean {
            val id = callInstances[call] ?: return false
            return callInfos[id]?.ownCall == true
        }

        /** Re-assert Telecom mic mute while we own the active call (hold loop). */
        fun forceMuteActive(): Boolean {
            val svc = activeService ?: return false
            if (isOwnCallInProgress() || (BuildConfig.STANDALONE && CallAudioService.isOwnerHandlingCall())) return false
            return try {
                svc.setMuted(true)
                true
            } catch (e: Exception) {
                Log.w(TAG, "forceMuteActive failed: ${e.message}")
                false
            }
        }

        /** The owner's own call: take back the Telecom mute this app may have set. */
        fun unmuteOwnCall(): Boolean {
            val svc = activeService ?: return false
            return try {
                svc.setMuted(false)
                Log.i(TAG, "InCallService.setMuted(false) for the owner's own call")
                true
            } catch (e: Exception) {
                Log.w(TAG, "unmuteOwnCall failed: ${e.message}")
                false
            }
        }

        /**
         * Defer-ring path: answer the ringing call once CallAudioService confirms the agent.
         * Standalone with [instanceId]: that call only, and only while it still rings.
         */
        fun answerActiveIfHeld(instanceId: Long = NO_CALL_INSTANCE): Boolean {
            if (activeService == null) return false
            if (!BuildConfig.STANDALONE) {
                // Bridge: the selected call, but never an emergency callback and never a
                // call that is not a ringing incoming one (a dialed call also starts NEW).
                val held = activeCall ?: return false
                if (bridgeRefusesHeldAnswer(isOwnersOnly(held), isRingingIncoming(held))) return false
                return try {
                    if (held.state == Call.STATE_RINGING || held.state == Call.STATE_NEW) {
                        held.answer(VideoProfile.STATE_AUDIO_ONLY)
                        Log.i(TAG, "answerActiveIfHeld issued")
                        true
                    } else {
                        false
                    }
                } catch (e: Exception) {
                    Log.w(TAG, "answerActiveIfHeld failed: ${e.message}")
                    false
                }
            }
            val call = if (instanceId != NO_CALL_INSTANCE) {
                callOf(instanceId)?.takeIf(::isRingingIncoming)
            } else {
                ringingCall()
            } ?: return false
            if (isOwnersOnly(call)) {
                Log.w(TAG, "answerActiveIfHeld refused: an emergency service calls back (the owner's call)")
                return false
            }
            val id = callInstances[call] ?: NO_CALL_INSTANCE
            if (id != NO_CALL_INSTANCE) selectActiveCall(call, id)
            return try {
                call.answer(VideoProfile.STATE_AUDIO_ONLY)
                Log.i(TAG, "answerActiveIfHeld issued via InCallService instance=$id state=${call.state}")
                true
            } catch (e: Exception) {
                Log.w(TAG, "answerActiveIfHeld failed: ${e.message}")
                false
            }
        }

        /**
         * Agent `answer_plan` with `reject`: decline the ringing call without answering it.
         * An emergency service calling back is declined only by the owner ([byOwner]).
         * With [instanceId]: that call only, and only while it still rings.
         */
        fun rejectRinging(byOwner: Boolean = false, instanceId: Long = NO_CALL_INSTANCE): Boolean {
            if (activeService == null) return false
            val call = if (instanceId != NO_CALL_INSTANCE) {
                callOf(instanceId)?.takeIf(::isRingingIncoming)
            } else {
                ringingCall()
            } ?: return false
            if (!byOwner && isOwnersOnly(call)) {
                Log.w(TAG, "rejectRinging refused: an emergency service calls back (the owner's call)")
                return false
            }
            return try {
                call.reject(false, null)
                Log.i(TAG, "rejectRinging issued")
                true
            } catch (e: Exception) {
                Log.w(TAG, "rejectRinging failed: ${e.message}")
                false
            }
        }

        /** Agent hangup: disconnect the active Telecom call if we own InCallService. */
        fun disconnectActive(expectedInstanceId: Long = NO_CALL_INSTANCE): Boolean {
            if (expectedInstanceId != NO_CALL_INSTANCE && activeCallInstance.get() != expectedInstanceId) {
                return false
            }
            val call = activeCall ?: return false
            if (call !in liveCalls) return false
            return try {
                call.disconnect()
                Log.i(TAG, "disconnectActive issued")
                true
            } catch (e: Exception) {
                Log.w(TAG, "disconnectActive failed: ${e.message}")
                false
            }
        }

        /** The owner (call screen) ends call [instanceId] only; false when it is not there. */
        fun disconnectInstance(instanceId: Long): Boolean {
            val call = callOf(instanceId) ?: return false
            return try {
                call.disconnect()
                Log.i(TAG, "disconnect issued instance=$instanceId")
                true
            } catch (e: Exception) {
                Log.w(TAG, "disconnect failed instance=$instanceId: ${e.message}")
                false
            }
        }

        /** Standalone owner call state snapshot for [OwnerCallActivity]. */
        data class OwnerCallSnapshot(
            val state: Int,
            val number: String,
            val speakerOn: Boolean,
            val micMuted: Boolean,
            val connectTimeMs: Long,
            /** The call's instance (0 = not known). */
            val instanceId: Long = NO_CALL_INSTANCE,
        )

        /**
         * The call screen's call [instanceId] (0 = the call there is): not known while the
         * in-call service is not bound, gone once Telecom removed it ([CallScreenRules]).
         */
        internal fun ownerCallLookup(instanceId: Long): Pair<CallScreenRules.Seen, OwnerCallSnapshot?> {
            if (activeService == null) return CallScreenRules.Seen.NOT_BOUND to null
            val snap = ownerCallSnapshot(instanceId) ?: return CallScreenRules.Seen.GONE to null
            return CallScreenRules.Seen.LIVE to snap
        }

        fun ownerCallSnapshot(instanceId: Long = NO_CALL_INSTANCE): OwnerCallSnapshot? {
            val svc = activeService ?: return null
            val call = if (instanceId != NO_CALL_INSTANCE) callOf(instanceId) else preferredLiveCall()
            if (call == null) return null
            val audio = try {
                @Suppress("DEPRECATION")
                svc.callAudioState
            } catch (_: Exception) {
                null
            }
            val speaker = audio?.route == CallAudioState.ROUTE_SPEAKER
            val muted = audio?.isMuted ?: false
            val num = try {
                call.details?.handle?.schemeSpecificPart?.trim().orEmpty()
            } catch (_: Exception) {
                ""
            }
            val connectedMs = try {
                call.details?.connectTimeMillis ?: 0L
            } catch (_: Exception) {
                0L
            }
            return OwnerCallSnapshot(call.state, num, speaker, muted, connectedMs, callInstances[call] ?: NO_CALL_INSTANCE)
        }

        /** The owner answers call [instanceId] (0 = the call that rings), only while it rings. */
        fun answerForOwner(instanceId: Long = NO_CALL_INSTANCE): Boolean {
            val call = if (instanceId != NO_CALL_INSTANCE) {
                callOf(instanceId)?.takeIf(::isRingingIncoming)
            } else {
                ringingCall()
            } ?: return false
            return try {
                call.answer(VideoProfile.STATE_AUDIO_ONLY)
                unmuteOwnCall()
                true
            } catch (e: Exception) {
                Log.w(TAG, "answerForOwner failed: ${e.message}")
                false
            }
        }

        /**
         * The owner's second call ended and the call put on hold for it is the only call
         * left: take it off hold. Its instance; 0 when there is no such call.
         */
        fun resumeHeldCallForOwner(): Long {
            if (activeService == null) return NO_CALL_INSTANCE
            val open = liveCalls.filter { it.state != Call.STATE_DISCONNECTED && it.state != Call.STATE_DISCONNECTING }
            val held = open.singleOrNull()?.takeIf { it.state == Call.STATE_HOLDING } ?: return NO_CALL_INSTANCE
            val id = callInstances[held] ?: NO_CALL_INSTANCE
            return try {
                held.unhold()
                Log.i(TAG, "held call taken off hold for the owner instance=$id")
                id
            } catch (e: Exception) {
                Log.w(TAG, "unhold for the owner failed: ${e.message}")
                NO_CALL_INSTANCE
            }
        }

        @Suppress("DEPRECATION")
        fun setSpeakerphone(on: Boolean): Boolean {
            val svc = activeService ?: return false
            return try {
                svc.setAudioRoute(
                    if (on) CallAudioState.ROUTE_SPEAKER else CallAudioState.ROUTE_WIRED_OR_EARPIECE,
                )
                true
            } catch (e: Exception) {
                Log.w(TAG, "setSpeakerphone failed: ${e.message}")
                false
            }
        }

        fun setOwnerMuted(muted: Boolean): Boolean {
            val svc = activeService ?: return false
            return try {
                svc.setMuted(muted)
                true
            } catch (e: Exception) {
                Log.w(TAG, "setOwnerMuted failed: ${e.message}")
                false
            }
        }

        fun sendDtmfBurst(digit: Char) {
            val call = preferredLiveCall() ?: return
            try {
                call.playDtmfTone(digit)
                addCallHandler.postDelayed({
                    try {
                        call.stopDtmfTone()
                    } catch (_: Exception) {
                    }
                }, 180L)
            } catch (e: Exception) {
                Log.w(TAG, "sendDtmfBurst failed: ${e.message}")
            }
        }
    }
}

/**
 * Bridge [SilentInCallService.answerActiveIfHeld]: do not answer an emergency callback,
 * and do not answer a call that is not a ringing incoming one (`isOwnersOnly || !isRingingIncoming`).
 */
internal fun bridgeRefusesHeldAnswer(ownersOnly: Boolean, ringingIncoming: Boolean): Boolean =
    ownersOnly || !ringingIncoming
