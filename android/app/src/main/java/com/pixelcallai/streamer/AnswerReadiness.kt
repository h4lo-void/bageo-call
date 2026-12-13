package com.pixelcallai.streamer

import android.Manifest
import android.app.role.RoleManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.SystemClock
import androidx.core.content.ContextCompat
import org.json.JSONObject

/**
 * What stops the AI from answering a call, judged the same way as the console's home page
 * (`module_ok`, `call_perms_ok`, `dialer_ok`, `screening_ok` and the Gemini key). Shared by the
 * home page's native state and the standing notification.
 */
object AnswerReadiness {
    enum class Gap { NONE, MODULE, PERMISSIONS, DIALER, SCREENING, KEY }

    /** What answering a call needs: the runtime permissions without the notification one. */
    val callPermissions: List<String> = listOf(
        Manifest.permission.RECORD_AUDIO,
        Manifest.permission.READ_PHONE_STATE,
        Manifest.permission.READ_PHONE_NUMBERS,
        Manifest.permission.READ_CALL_LOG,
        Manifest.permission.ANSWER_PHONE_CALLS,
        Manifest.permission.CALL_PHONE,
    )

    val privilegedPermissions: List<String> = listOf(
        "android.permission.CAPTURE_AUDIO_OUTPUT",
        "android.permission.MODIFY_PHONE_STATE",
        "android.permission.CONTROL_INCALL_EXPERIENCE",
    )

    private const val KEY_CHECK_GAP_MS = 15_000L

    /** Whether Bageo has a Gemini key; null until read (not known = not reported as missing). */
    @Volatile private var keySet: Boolean? = null
    @Volatile private var keyCheckedAt = 0L
    @Volatile private var keyChecking = false

    private fun granted(ctx: Context, perm: String): Boolean =
        ContextCompat.checkSelfPermission(ctx, perm) == PackageManager.PERMISSION_GRANTED

    fun isPrivilegedSystemApp(ctx: Context): Boolean {
        val info = ctx.applicationInfo
        return (info.flags and ApplicationInfo.FLAG_SYSTEM) != 0 &&
            info.sourceDir.orEmpty().contains("/priv-app/")
    }

    fun moduleOk(ctx: Context): Boolean =
        isPrivilegedSystemApp(ctx) && privilegedPermissions.all { granted(ctx, it) }

    fun callPermsOk(ctx: Context): Boolean = callPermissions.all { granted(ctx, it) }

    fun dialerOk(ctx: Context): Boolean =
        DialerRoleHelper.isDefaultDialer(ctx) ||
            ctx.getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_DIALER) == true

    fun screeningOk(ctx: Context): Boolean =
        ctx.getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_CALL_SCREENING) == true

    /** The first thing that keeps the AI from answering, or [Gap.NONE]. */
    fun firstGap(ctx: Context): Gap = when {
        !moduleOk(ctx) -> Gap.MODULE
        !callPermsOk(ctx) -> Gap.PERMISSIONS
        !dialerOk(ctx) -> Gap.DIALER
        !screeningOk(ctx) -> Gap.SCREENING
        keySet == false -> Gap.KEY
        else -> Gap.NONE
    }

    /**
     * Reads whether a Gemini key is set, off the main thread, at most every few seconds.
     * [onChanged] runs on that thread when the answer differs from the last one.
     */
    fun refreshKey(onChanged: () -> Unit) {
        if (!BuildConfig.STANDALONE || keyChecking) return
        val now = SystemClock.elapsedRealtime()
        if (keyCheckedAt != 0L && now - keyCheckedAt < KEY_CHECK_GAP_MS) return
        keyChecking = true
        Thread({
            try {
                val res = EmbeddedAgent.http("GET", "/calls/api/settings", mapOf("X-Bageo-Console" to "1"))
                val settings = if (res != null && res.ok) {
                    JSONObject(String(res.body, Charsets.UTF_8)).optJSONObject("settings")
                } else {
                    null
                }
                if (settings != null) {
                    val isSet = settings.optBoolean("gemini_api_key_set", true)
                    val before = keySet
                    keySet = isSet
                    if (before != isSet) onChanged()
                }
            } catch (_: Exception) {
            } finally {
                keyCheckedAt = SystemClock.elapsedRealtime()
                keyChecking = false
            }
        }, "answer-readiness").start()
    }
}
