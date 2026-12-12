// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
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

    /** Small icon, colour and large icon in one call; [alert] picks the badge version. */
    fun apply(ctx: Context, b: NotificationCompat.Builder, alert: Boolean = false): NotificationCompat.Builder =
        b.setSmallIcon(if (alert) ALERT else NORMAL).setColor(accent(ctx)).setLargeIcon(largeIcon(ctx))

    private fun launcherName(icon: String?): String? = when (icon) {
        "blue", "black", "white", "line", "theme" -> "sa_launcher_$icon"
        else -> null
    }

    private var cachedIcon: String? = null
    private var cachedBitmap: Bitmap? = null

    /** The logo the owner picked as a large notification icon; null when none was picked. */
    @Synchronized
    fun largeIcon(ctx: Context): Bitmap? = try {
        val icon = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_APP_ICON, null)
        val name = launcherName(icon)
        if (name == null) {
            null
        } else if (cachedIcon == icon && cachedBitmap != null) {
            cachedBitmap
        } else {
            val id = ctx.resources.getIdentifier(name, "mipmap", ctx.packageName)
            val d = if (id != 0) ctx.getDrawable(id) else null
            if (d == null) {
                null
            } else {
                val size = (ctx.resources.displayMetrics.density * 64).toInt().coerceAtLeast(96)
                val bmp = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
                d.setBounds(0, 0, size, size)
                d.draw(Canvas(bmp))
                cachedIcon = icon
                cachedBitmap = bmp
                bmp
            }
        }
    } catch (_: Exception) {
        null
    }
}