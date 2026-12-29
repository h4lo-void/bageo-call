// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.Activity
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.telecom.TelecomManager
import android.util.Log

/**
 * Hard takeover: become default dialer + call-screening holder, and suspend
 * Google Dialer in-call UI so Telecom cannot show their full-screen CUI.
 * Only in AI mode: in normal phone mode ([Prefs.isAiCallEnabled] false) these do nothing,
 * and [PhoneModeManager] gives the phone app back to Google Phone.
 *
 * Restore Google Dialer later (documented in android/README.md):
 *   pm enable com.google.android.dialer
 *   cmd role add-role-holder android.app.role.DIALER com.google.android.dialer
 *   telecom set-default-dialer com.google.android.dialer
 */
object DialerRoleHelper {
    const val REQ_DIALER_ROLE = 7101

    /** Competing UI packages/components on Pixel (safe to re-enable). */
    private val SUSPEND_PACKAGES = listOf(
        "com.google.android.dialer",
    )
    private val SUSPEND_COMPONENTS = listOf(
        "com.google.android.dialer/com.android.incallui.InCallServiceImpl",
        "com.google.android.dialer/com.android.incallui.InCallActivity",
        "com.google.android.dialer/com.android.incallui.LegacyInCallActivity",
    )

    fun isDefaultDialer(context: Context): Boolean {
        return try {
            val tm = context.getSystemService(TelecomManager::class.java)
            tm?.defaultDialerPackage == context.packageName
        } catch (_: Exception) {
            false
        }
    }

    /**
     * True when this app is the default phone app, or when it should not take that role.
     * False when the role commands ran but the phone app has not settled yet: right after
     * boot that only used to be a log line, so the screen can say the phone is still starting.
     */
    fun ensureRoles(context: Context): Boolean {
        if (!Prefs.isAiCallEnabled(context)) {
            Log.i(TAG, "normal phone mode: leave the phone app alone")
            return true
        }
        // The app's copy still says AI while the script makes the phone a normal phone:
        // taking the phone app role back now would fight that script.
        if (!PhoneModeManager.mayTakePhoneRoles(context)) {
            Log.i(TAG, "switching to (or already) a normal phone: leave the phone app alone")
            return true
        }
        synchronized(rootLock) {
            // A switch to a normal phone started on the way. That is not "the phone app
            // never settled": reporting false here made the screen wait and then show a
            // dialer error for a switch the owner had already cancelled.
            if (!tryRootRoles(context)) return true
            suspendCompetingDialerUi(context)
        }
        if (isDefaultDialer(context)) {
            Log.i(TAG, "already default dialer")
            return true
        }
        Log.w(TAG, "not default dialer yet; root/role may still settle")
        return false
    }

    /** Held while [ensureRoles] runs its root commands. */
    private val rootLock = Any()

    /**
     * A switch to a normal phone waits here (after it marked itself as running) until role
     * commands already on their way are done: the next one sees the switch and stops, so
     * none lands after the script has taken the roles away.
     */
    fun waitForRoleCommands() {
        synchronized(rootLock) {}
    }

    fun requestDialerRole(activity: Activity) {
        if (!Prefs.isAiCallEnabled(activity)) return
        ensureRoles(activity)
        if (isDefaultDialer(activity)) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val rm = activity.getSystemService(RoleManager::class.java) ?: return
            if (rm.isRoleAvailable(RoleManager.ROLE_DIALER) && !rm.isRoleHeld(RoleManager.ROLE_DIALER)) {
                try {
                    activity.startActivityForResult(
                        rm.createRequestRoleIntent(RoleManager.ROLE_DIALER),
                        REQ_DIALER_ROLE,
                    )
                    return
                } catch (e: Exception) {
                    Log.w(TAG, "ROLE_DIALER request failed: ${e.message}")
                }
            }
        }
        try {
            val i = Intent(TelecomManager.ACTION_CHANGE_DEFAULT_DIALER)
                .putExtra(TelecomManager.EXTRA_CHANGE_DEFAULT_DIALER_PACKAGE_NAME, activity.packageName)
            activity.startActivity(i)
        } catch (e: Exception) {
            Log.w(TAG, "CHANGE_DEFAULT_DIALER failed: ${e.message}")
        }
    }

    /**
     * Suspend Google Dialer UI after we hold ROLE_DIALER.
     * Does NOT disable com.android.phone (telephony stack).
     */
    fun suspendCompetingDialerUi(context: Context) {
        for (c in SUSPEND_COMPONENTS) {
            if (!stillAi(context)) return
            rootPm("pm disable $c")
        }
        for (pkg in SUSPEND_PACKAGES) {
            if (!stillAi(context)) return
            // disable-user keeps package restorable; prefer after we are default dialer.
            rootPm("pm disable-user --user 0 $pkg")
        }
        Log.i(TAG, "suspended competing dialer UI packages/components")
    }

    /**
     * Checked before every root command: each may take up to 5 seconds, and a switch to a
     * normal phone that starts meanwhile must not get a role or Google Phone taken back.
     */
    private fun stillAi(context: Context): Boolean {
        if (PhoneModeManager.mayTakePhoneRoles(context)) return true
        Log.i(TAG, "a switch to a normal phone began: the remaining role commands are dropped")
        return false
    }

    /**
     * Manual recovery only; the normal-phone switch uses the module's root script
     * (apply_mode.sh). True when every command succeeded.
     */
    fun restoreCompetingDialerUi(): Boolean {
        var ok = true
        for (pkg in SUSPEND_PACKAGES) {
            ok = rootPm("pm enable $pkg") && ok
        }
        for (c in SUSPEND_COMPONENTS) {
            // LegacyInCallActivity only exists in older Google Phone versions.
            val done = rootPm("pm enable $c")
            if (!c.endsWith("LegacyInCallActivity")) ok = done && ok
        }
        ok = rootPm("cmd role add-role-holder android.app.role.DIALER com.google.android.dialer") && ok
        ok = rootPm("telecom set-default-dialer com.google.android.dialer") && ok
        Log.i(TAG, "restored Google Dialer as default (manual recovery) ok=$ok")
        return ok
    }

    /** False when a switch to a normal phone began on the way (the rest is left undone). */
    private fun tryRootRoles(context: Context): Boolean {
        val pkg = context.packageName
        val cmds = listOf(
            "cmd role add-role-holder android.app.role.DIALER $pkg",
            "cmd role add-role-holder android.app.role.CALL_SCREENING $pkg",
            "telecom set-default-dialer $pkg",
            "cmd appops set $pkg ACCESS_NOTIFICATION_POLICY allow",
        )
        for (c in cmds) {
            if (!stillAi(context)) return false
            rootPm(c)
        }
        return true
    }

    /** Runs under `toybox timeout` (see [RootShell]); true when the command exited 0. */
    private fun rootPm(cmd: String): Boolean {
        val out = RootShell.run(cmd, 5)
        if (!out.ok) Log.w(TAG, "root cmd failed exit=${out.exit}: $cmd")
        return out.ok
    }

    private const val TAG = "DialerRoleHelper"
}
