// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.os.SystemClock
import android.telecom.TelecomManager
import android.telephony.TelephonyManager
import android.util.Log
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Standalone: the two call states that must survive the app's process while a call is
 * up. Android can stop and restart the app in the middle of a call; Telecom keeps the
 * call and hands it to the new process, which knew nothing of it:
 * - the owner has the call (answered it, took it over, or it rings for them): without
 *   this the AI took the owner's call;
 * - the AI dialed the call (the agent's `place_call`): without this the call counted as
 *   dialed by the owner and the microphone opened.
 *
 * Kept in device-protected storage (works before the first unlock), read back once per
 * process, and only while the phone still has a call; a reboot or a call that ended
 * meanwhile drops it.
 */
internal object CallStateStore {
    private const val TAG = "CallStateStore"
    private const val PREFS = "bageo_call_state"
    private const val KEY = "state"
    private const val VERSION = "1"
    /** No call lasts this long; an older state is a leftover. */
    const val MAX_AGE_MS = 12L * 60 * 60 * 1000

    /** The agent's `place_call` the call service is dialing or has up. */
    data class AgentDial(val callId: String, val number: String, val taskId: String, val dialed: Boolean)

    data class Saved(val ownerHandling: Boolean, val agentDial: AgentDial?) {
        val isEmpty: Boolean get() = !ownerHandling && agentDial == null
    }

    private val EMPTY = Saved(ownerHandling = false, agentDial = null)

    @Volatile
    private var appContext: Context? = null
    @Volatile
    private var current: Saved = EMPTY
    private val restored = AtomicBoolean(false)
    /** The agent's dial read back, for the call service to take over once it runs. */
    @Volatile
    private var restoredDial: AgentDial? = null

    fun attach(context: Context) {
        if (appContext == null) appContext = context.applicationContext
    }

    fun setOwnerHandling(on: Boolean) {
        if (current.ownerHandling == on) return
        update(current.copy(ownerHandling = on))
    }

    fun setAgentDial(dial: AgentDial?) {
        if (current.agentDial == dial) return
        update(current.copy(agentDial = dial))
    }

    /** No call is left: nothing may reach the next call. */
    fun clear() {
        restoredDial = null
        if (current.isEmpty) return
        update(EMPTY)
    }

    /** The dial read back at start, once (null when there is none). */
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
            if (next.isEmpty) edit.remove(KEY) else edit.putString(KEY, encode(next, SystemClock.elapsedRealtime()))
            edit.apply()
        } catch (e: Exception) {
            Log.w(TAG, "call state not saved: ${e.message}")
        }
    }

    /**
     * Once per process (call service or in-call service start, whichever is first): read
     * the saved state back while the phone still has a call. [apply] gets it before
     * Telecom hands the calls over again.
     */
    fun restoreOnce(context: Context, apply: (Saved) -> Unit) {
        if (!BuildConfig.STANDALONE) return
        attach(context)
        if (!restored.compareAndSet(false, true)) return
        val ctx = context.applicationContext
        val text = try {
            prefs(ctx).getString(KEY, null)
        } catch (_: Exception) {
            null
        } ?: return
        val saved = decode(text, SystemClock.elapsedRealtime())
        if (saved == null || saved.isEmpty || !callInProgress(ctx)) {
            Log.i(TAG, "saved call state dropped (none valid, or no call is up)")
            try {
                prefs(ctx).edit().remove(KEY).apply()
            } catch (_: Exception) {
            }
            return
        }
        current = saved
        restoredDial = saved.agentDial
        Log.w(
            TAG,
            "call state read back after a restart: owner_has_call=${saved.ownerHandling} " +
                "agent_dial=${saved.agentDial != null} dialed=${saved.agentDial?.dialed == true}",
        )
        apply(saved)
    }

    private fun callInProgress(ctx: Context): Boolean {
        try {
            val telecom = ctx.getSystemService(TelecomManager::class.java)
            if (telecom != null) return telecom.isInManagedCall
        } catch (_: Exception) {
        }
        return try {
            @Suppress("DEPRECATION")
            ctx.getSystemService(TelephonyManager::class.java)?.callState != TelephonyManager.CALL_STATE_IDLE
        } catch (_: Exception) {
            false
        }
    }

    private fun prefs(ctx: Context) =
        ctx.createDeviceProtectedStorageContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    // ------------------------------------------------------------- format (tested on a computer)

    /** One `key=value` line each; values URL-encoded. [savedAt] is [SystemClock.elapsedRealtime]. */
    fun encode(state: Saved, savedAt: Long): String {
        val lines = mutableListOf("v=$VERSION", "at=$savedAt", "owner=${if (state.ownerHandling) 1 else 0}")
        state.agentDial?.let { d ->
            lines += "dial_id=${enc(d.callId)}"
            lines += "dial_number=${enc(d.number)}"
            lines += "dial_task=${enc(d.taskId)}"
            lines += "dial_up=${if (d.dialed) 1 else 0}"
        }
        return lines.joinToString("\n")
    }

    /**
     * The state in [text], or null when it is not one, was saved before a reboot
     * ([now] is earlier than its time) or is older than [MAX_AGE_MS].
     */
    fun decode(text: String, now: Long): Saved? {
        val kv = text.lineSequence()
            .mapNotNull { line -> line.indexOf('=').takeIf { it > 0 }?.let { line.substring(0, it) to line.substring(it + 1) } }
            .toMap()
        if (kv["v"] != VERSION) return null
        val at = kv["at"]?.toLongOrNull() ?: return null
        if (now < at || now - at > MAX_AGE_MS) return null
        val owner = when (kv["owner"]) {
            "1" -> true
            "0" -> false
            else -> return null
        }
        val dial = kv["dial_id"]?.let { id ->
            val callId = dec(id) ?: return null
            if (callId.isBlank()) return null
            AgentDial(
                callId = callId,
                number = kv["dial_number"]?.let(::dec) ?: "",
                taskId = kv["dial_task"]?.let(::dec) ?: "",
                dialed = kv["dial_up"] == "1",
            )
        }
        return Saved(owner, dial)
    }

    private fun enc(s: String): String = URLEncoder.encode(s, "UTF-8")

    private fun dec(s: String): String? = try {
        URLDecoder.decode(s, "UTF-8")
    } catch (_: Exception) {
        null
    }
}
