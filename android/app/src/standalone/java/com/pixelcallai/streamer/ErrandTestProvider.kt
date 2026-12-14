// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.Binder
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Log

/**
 * Errand tests from a computer, without tapping the screen (`tools/errand_test/`):
 *
 * `adb shell su -c 'content call --uri content://com.pixelcallai.streamer.errand-test --method <action> [--arg <arg>]'`
 *
 * Actions: `enable`, `disable`, `status`, `create`, `list`, `live`, `cancel`, `say`. Only root may
 * call ([ErrandTestEntry.refusal]), and only while USB or wireless debugging is on; the agent
 * checks the caller again and keeps the entry off until `enable`, for an hour at most, and off
 * again after any restart. adb's own shell (uid 2000) is refused: other apps can get it too
 * (Shizuku, a paired wireless adb). The provider needs `DUMP`, but that is only a first gate:
 * privileged and platform-signed apps can hold it, and it can be granted with `pm grant`, so
 * the caller's uid decides. The answer is one Bundle value, [ErrandTestEntry.RESULT_KEY]:
 * `{"status", "body"}` as JSON.
 */
class ErrandTestProvider : ContentProvider() {
    override fun onCreate(): Boolean = true

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        val uid = Binder.getCallingUid()
        val ctx = context?.applicationContext
        val refused = ErrandTestEntry.refusal(uid, ctx != null && ErrandTestEntry.debuggingOn(ctx))
        if (refused != null || ctx == null) {
            Log.w(TAG, "refused a call from uid $uid")
            return result(refused ?: ErrandTestEntry.answer(503, "agent_not_ready"))
        }
        val identity = Binder.clearCallingIdentity()
        try {
            return result(ErrandTestEntry.run(ctx, uid, method, arg.orEmpty()))
        } finally {
            Binder.restoreCallingIdentity(identity)
        }
    }

    private fun result(json: String): Bundle = Bundle().apply { putString(ErrandTestEntry.RESULT_KEY, json) }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor? = null

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?,
    ): Int = 0

    private companion object {
        const val TAG = "ErrandTestProvider"
    }
}

/** What [ErrandTestProvider] decides itself, and its way into the agent. */
object ErrandTestEntry {
    const val ROOT_UID = 0
    const val RESULT_KEY = "json"
    /** A test call that starts the agent waits this long for it. */
    private const val READY_WAIT_MS = 20_000L

    fun callerAllowed(uid: Int): Boolean = uid == ROOT_UID

    /** The answer for a caller turned away here; null: it goes on to the agent. */
    fun refusal(uid: Int, debuggingOn: Boolean): String? = when {
        !callerAllowed(uid) -> answer(403, "caller_not_allowed")
        !debuggingOn -> answer(403, "debugging_off")
        else -> null
    }

    /** An error answer in the agent's shape. */
    fun answer(status: Int, code: String): String =
        """{"status":$status,"body":{"ok":false,"code":"$code","error":"$code"}}"""

    /** USB debugging or wireless debugging is on (Developer options). */
    fun debuggingOn(ctx: Context): Boolean {
        val cr = ctx.contentResolver
        return Settings.Global.getInt(cr, Settings.Global.ADB_ENABLED, 0) == 1 ||
            Settings.Global.getInt(cr, "adb_wifi_enabled", 0) == 1
    }

    /**
     * The answer while the agent is not running, without starting it: the entry is off then (a
     * new agent starts with it off). Null for `enable`, the one action that starts the agent.
     */
    fun whileStopped(action: String): String? = when (action) {
        "enable" -> null
        "status", "disable" -> """{"status":200,"body":{"ok":true,"on":false,"left_s":0}}"""
        else -> answer(403, "test_entry_off")
    }

    /** The agent answered that it is still starting (nothing was done). */
    fun notReady(json: String): Boolean =
        json.contains("\"status\":503") && json.contains("\"code\":\"agent_not_ready\"")

    /**
     * One action through the agent. Only `enable` starts it; while it runs, the agent answers
     * anything with the entry off before it needs its routes. Blocks.
     */
    fun run(ctx: Context, uid: Int, action: String, arg: String): String {
        if (!BuildConfig.STANDALONE) return answer(503, "agent_not_ready")
        if (!EmbeddedAgent.status().running) {
            whileStopped(action)?.let { return it }
            if (!EmbeddedAgent.ensureStarted(ctx)) return answer(503, "agent_not_ready")
        }
        val first = callAgent(uid, action, arg)
        if (!notReady(first)) return first
        val deadline = SystemClock.elapsedRealtime() + READY_WAIT_MS
        while (SystemClock.elapsedRealtime() < deadline) {
            val st = EmbeddedAgent.status()
            if (!st.running || st.ready) break
            Thread.sleep(200)
        }
        return callAgent(uid, action, arg)
    }

    private fun callAgent(uid: Int, action: String, arg: String): String {
        val raw = try {
            nativeCall(uid, action.toByteArray(Charsets.UTF_8), arg.toByteArray(Charsets.UTF_8))
        } catch (t: Throwable) {
            Log.w("ErrandTestEntry", "nativeCall failed: ${t.javaClass.simpleName}")
            null
        }
        return raw?.let { String(it, Charsets.UTF_8) } ?: answer(503, "agent_not_ready")
    }

    @JvmStatic
    private external fun nativeCall(caller: Int, action: ByteArray, arg: ByteArray): ByteArray?
}
