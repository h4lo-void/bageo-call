// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs

/**
 * Standalone: the two call states that must survive the app's process while a call is
 * up. Android can stop and restart the app in the middle of a call; Telecom keeps the
 * call and hands it to the new process, which knew nothing of it:
 * - the owner has the call (answered it, took it over, or it rings for them): without
 *   this the AI took the owner's call;
 * - the AI dialed the call (the agent's `place_call`): without this the call counted as
 *   dialed by the owner and the microphone opened.
 *
 * Each state is kept with the call it belongs to ([Saved.callKey]: Telecom's creation
 * time of the call and its direction; no number) and the boot it was saved in, in
 * device-protected storage. After a restart it is applied only to that very call when
 * Telecom hands it over again ([matchCall]); another call, another boot, or no such
 * call within [MATCH_WINDOW_MS] drops it: nothing is muted or kept from the AI then.
 */
internal object CallStateStore {
    private const val TAG = "CallStateStore"
    private const val PREFS = "bageo_call_state"
    private const val KEY = "state"
    private const val VERSION = "2"
    /** No call lasts this long; an older state is a leftover. */
    const val MAX_AGE_MS = 12L * 60 * 60 * 1000
    /**
     * Telecom hands the calls over again after the restart, usually at once but later on a
     * busy phone: a state its call did not come back for within this time is dropped.
     */
    const val MATCH_WINDOW_MS = 60_000L
    /** Boot times (wall clock minus time since boot) of one boot may differ this much (clock set by the network). */
    const val SAME_BOOT_SLACK_MS = 2L * 60 * 1000

    /** The agent's `place_call` the call service is dialing or has up (no number kept). */
    data class AgentDial(val callId: String, val taskId: String, val dialed: Boolean)

    data class Saved(val ownerHandling: Boolean, val agentDial: AgentDial?, val callKey: String?) {
        val isEmpty: Boolean get() = !ownerHandling && agentDial == null
    }

    /** Which boot: Android's boot count, and when the phone started (ms since 1970). */
    data class BootStamp(val count: Int?, val startedAt: Long)

    private val EMPTY = Saved(ownerHandling = false, agentDial = null, callKey = null)

    @Volatile
    private var appContext: Context? = null
    @Volatile
    private var current: Saved = EMPTY
    private val loaded = AtomicBoolean(false)
    /** Read back at start, waiting for its call ([matchCall]). */
    @Volatile
    private var pending: Saved? = null
    @Volatile
    private var pendingSince = 0L
    /** The agent's dial of a matched call, for the call service to take over once it runs. */
    @Volatile
    private var restoredDial: AgentDial? = null

    fun attach(context: Context) {
        if (appContext == null) appContext = context.applicationContext
    }

    /** The owner has the call [callKey] ([on]), or no longer has a call. */
    fun setOwnerHandling(on: Boolean, callKey: String?) {
        if (current.ownerHandling == on && (!on || callKey == null || callKey == current.callKey)) return
        val key = if (on) callKey ?: current.callKey else current.callKey.takeIf { current.agentDial != null }
        update(current.copy(ownerHandling = on, callKey = key))
    }

    /** The agent's dial, and the call it is once it is up ([callKey]). */
    fun setAgentDial(dial: AgentDial?, callKey: String?) {
        val key = when {
            dial == null -> current.callKey.takeIf { current.ownerHandling }
            callKey != null -> callKey
            else -> current.callKey
        }
        if (current.agentDial == dial && current.callKey == key) return
        update(current.copy(agentDial = dial, callKey = key))
    }

    /** No call is left: nothing may reach the next call. */
    fun clear() {
        restoredDial = null
        pending = null
        if (current.isEmpty) return
        update(EMPTY)
    }

    /** The dial of a call matched after a restart, once (null when there is none). */
    fun takeRestoredDial(): AgentDial? {
        val d = restoredDial
        restoredDial = null
        return d
    }

    private fun update(next: Saved) {
        if (!BuildConfig.STANDALONE) return
        current = next
        val ctx = appContext ?: return
        try {
            val edit = prefs(ctx).edit()
            if (next.isEmpty) edit.remove(KEY) else edit.putString(KEY, encode(next, SystemClock.elapsedRealtime(), bootStamp(ctx)))
            // Written at once: the app may be stopped right after (that is what this is for).
            edit.commit()
        } catch (e: Exception) {
            Log.w(TAG, "call state not saved: ${e.message}")
        }
    }

    /**
     * Once per process (call service or in-call service start, whichever is first): read
     * the saved state back. It waits for its own call ([matchCall]); a state of another
     * boot or too old is dropped now.
     */
    fun load(context: Context) {
        if (!BuildConfig.STANDALONE) return
        attach(context)
        if (!loaded.compareAndSet(false, true)) return
        val ctx = context.applicationContext
        val text = try {
            prefs(ctx).getString(KEY, null)
        } catch (_: Exception) {
            null
        } ?: return
        val saved = decode(text, SystemClock.elapsedRealtime(), bootStamp(ctx))
        if (saved == null || saved.isEmpty || saved.callKey == null) {
            Log.i(TAG, "saved call state dropped (another boot, too old, or no call to match)")
            dropStored(ctx)
            return
        }
        pending = saved
        pendingSince = SystemClock.elapsedRealtime()
        Log.i(TAG, "saved call state read back; waiting for its call")
    }

    /**
     * Telecom handed call [callKey] over: the saved state when it is that call's (applied
     * from now on), else null. A state no call matched within [MATCH_WINDOW_MS] is dropped.
     */
    fun matchCall(callKey: String?): Saved? {
        val p = pending ?: return null
        if (!stillWaiting(pendingSince, SystemClock.elapsedRealtime())) {
            pending = null
            appContext?.let { dropStored(it) }
            Log.i(TAG, "saved call state dropped: its call did not come back")
            return null
        }
        val match = stateFor(p, callKey) ?: return null
        pending = null
        current = match
        restoredDial = match.agentDial
        Log.w(
            TAG,
            "call state read back for its call: owner_has_call=${match.ownerHandling} " +
                "agent_dial=${match.agentDial != null} dialed=${match.agentDial?.dialed == true}",
        )
        return match
    }

    private fun dropStored(ctx: Context) {
        try {
            prefs(ctx).edit().remove(KEY).apply()
        } catch (_: Exception) {
        }
    }

    private fun bootStamp(ctx: Context): BootStamp {
        val count = try {
            Settings.Global.getInt(ctx.contentResolver, Settings.Global.BOOT_COUNT)
        } catch (_: Exception) {
            null
        }
        return BootStamp(count, System.currentTimeMillis() - SystemClock.elapsedRealtime())
    }

    private fun prefs(ctx: Context) =
        ctx.createDeviceProtectedStorageContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    // ------------------------------------------------------------- rules (tested on a computer)

    /** A state read back at [since] still waits for its call at [now] (both time since boot). */
    fun stillWaiting(since: Long, now: Long): Boolean = now >= since && now - since <= MATCH_WINDOW_MS

    /** The saved state [saved] applies to the call handed over as [callKey] only when it is that call. */
    fun stateFor(saved: Saved, callKey: String?): Saved? =
        if (callKey != null && saved.callKey != null && saved.callKey == callKey) saved else null

    /**
     * The same boot: Android's boot count when both are known, else the boot times within
     * [SAME_BOOT_SLACK_MS] (the time since boot alone cannot tell a restart apart).
     */
    fun sameBoot(saved: BootStamp, now: BootStamp): Boolean =
        if (saved.count != null && now.count != null) {
            saved.count == now.count
        } else {
            abs(saved.startedAt - now.startedAt) <= SAME_BOOT_SLACK_MS
        }

    /** One `key=value` line each; values URL-encoded. [savedAt] is the time since boot. */
    fun encode(state: Saved, savedAt: Long, boot: BootStamp): String {
        val lines = mutableListOf(
            "v=$VERSION",
            "at=$savedAt",
            "boot_count=${boot.count ?: ""}",
            "boot_at=${boot.startedAt}",
            "owner=${if (state.ownerHandling) 1 else 0}",
        )
        state.callKey?.let { lines += "call=${enc(it)}" }
        state.agentDial?.let { d ->
            lines += "dial_id=${enc(d.callId)}"
            lines += "dial_task=${enc(d.taskId)}"
            lines += "dial_up=${if (d.dialed) 1 else 0}"
        }
        return lines.joinToString("\n")
    }

    /**
     * The state in [text], or null when it is not one, was saved in another boot than
     * [boot], or is older than [MAX_AGE_MS] ([now] is the time since boot).
     */
    fun decode(text: String, now: Long, boot: BootStamp): Saved? {
        val kv = text.lineSequence()
            .mapNotNull { line -> line.indexOf('=').takeIf { it > 0 }?.let { line.substring(0, it) to line.substring(it + 1) } }
            .toMap()
        if (kv["v"] != VERSION) return null
        val at = kv["at"]?.toLongOrNull() ?: return null
        val bootAt = kv["boot_at"]?.toLongOrNull() ?: return null
        val saved = BootStamp(kv["boot_count"]?.toIntOrNull(), bootAt)
        if (!sameBoot(saved, boot)) return null
        if (now < at || now - at > MAX_AGE_MS) return null
        val owner = when (kv["owner"]) {
            "1" -> true
            "0" -> false
            else -> return null
        }
        val callKey = kv["call"]?.let { dec(it) ?: return null }?.takeIf { it.isNotBlank() }
        val dial = kv["dial_id"]?.let { id ->
            val callId = dec(id) ?: return null
            if (callId.isBlank()) return null
            AgentDial(
                callId = callId,
                taskId = kv["dial_task"]?.let(::dec) ?: "",
                dialed = kv["dial_up"] == "1",
            )
        }
        return Saved(owner, dial, callKey)
    }

    private fun enc(s: String): String = URLEncoder.encode(s, "UTF-8")

    private fun dec(s: String): String? = try {
        URLDecoder.decode(s, "UTF-8")
    } catch (_: Exception) {
        null
    }
}
