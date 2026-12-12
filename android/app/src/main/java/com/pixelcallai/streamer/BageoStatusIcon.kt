// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.os.Bundle
import androidx.annotation.ColorInt
import androidx.annotation.DrawableRes
import androidx.core.app.NotificationCompat

/**
 * The Bageo status-bar icon (a white myna on a clear background) and the notification colour
 * that follows the app icon the owner picked (the standalone app remembers it in `standalone_ui`).
 */
object BageoStatusIcon {
    @get:DrawableRes
    val NORMAL: Int get() = R.drawable.ic_stat_bageo

    /** The myna with a "!" badge: missed calls and warnings. */
    @get:DrawableRes
    val ALERT: Int get() = R.drawable.ic_stat_bageo_alert

    private const val PREFS = "standalone_ui"
    private const val KEY_APP_ICON = "app_icon"
    private const val FALLBACK = 0xFFFFCF4A.toInt()

    /** The colour resource that carries each app icon's main colour (the original icon is yellow). */
    private fun colorName(icon: String?): String = when (icon) {
        "blue" -> "sa_icon_blue_bg"
        "black" -> "sa_icon_black_bg"
        "white" -> "sa_icon_notif_white"
        "line" -> "sa_icon_notif_line"
        "theme" -> "sa_icon_theme_fg"
        else -> "ic_launcher_background"
    }

    @ColorInt
    fun accent(ctx: Context): Int = try {
        val icon = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_APP_ICON, null)
        val id = ctx.resources.getIdentifier(colorName(icon), "color", ctx.packageName)
        if (id != 0) ctx.getColor(id) else FALLBACK
    } catch (_: Exception) {
        FALLBACK
    }

    /** Small icon, colour and [extras] in one call; [alert] picks the badge version. */
    fun apply(ctx: Context, b: NotificationCompat.Builder, alert: Boolean = false): NotificationCompat.Builder =
        b.setSmallIcon(if (alert) ALERT else NORMAL).setColor(accent(ctx)).addExtras(extras())

    /** `Notification.EXTRA_PREFER_SMALL_ICON` (system API on Android 16 QPR2, public on Android 17). */
    private const val EXTRA_PREFER_SMALL_ICON = "android.app.preferSmallIcon"

    /**
     * Since Android 16 the circle at the start of a notification card shows the app's own icon
     * (`<application android:icon>`, the original yellow one), not the alias the owner picked.
     * This asks for the small icon there instead, tinted with [accent]. Android 16 QPR2 keeps
     * the request only for apps holding PACKAGE_VERIFICATION_AGENT (the standalone app, a
     * priv-app on the module's allow-list); older versions ignore it.
     */
    fun extras(): Bundle = Bundle().apply { putBoolean(EXTRA_PREFER_SMALL_ICON, true) }
}