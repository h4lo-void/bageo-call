// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.app.Activity
import java.util.Locale

/**
 * The app's own look (theme and language, as the page has them) for the screens Android draws
 * itself: the call screens, the live preview and the console's native parts. The page keeps its
 * choice in localStorage; [StandaloneUi] mirrors it into [Prefs] so it is known before any page
 * is loaded.
 */
object AppLook {

    /** [base] with the app's language and (when it is not "auto") dark or light applied. */
    fun wrap(base: Context): Context {
        return try {
            val mode = Prefs.appThemeMode(base)
            val tag = Prefs.appLanguage(base)
            if (mode == "auto" && tag.isBlank()) return base
            val cfg = Configuration(base.resources.configuration)
            if (mode != "auto") {
                val night = if (mode == "dark") Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
                cfg.uiMode = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
            }
            if (tag.isNotBlank()) {
                val locale = Locale.forLanguageTag(tag)
                if (locale.language.isNotEmpty()) {
                    cfg.setLocale(locale)
                    cfg.setLayoutDirection(locale)
                }
            }
            base.createConfigurationContext(cfg)
        } catch (_: Exception) {
            base
        }
    }

    /**
     * Android 13+: the next cold start's splash screen uses the app's own theme (white or black)
     * and the app icon the owner picked (the yellow bird for the original), however the app is
     * opened: icon, notification or recents. Android 12: the splash follows the phone, and the
     * icon only for a start from the home screen (the launcher entry's own theme).
     */
    fun applySplashTheme(activity: Activity) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        try {
            activity.splashScreen.setSplashScreenTheme(splashTheme(pickedIcon(activity), Prefs.appThemeMode(activity)))
        } catch (_: Exception) {
        }
    }

    private val ICON_ALIASES = listOf("white" to "LauncherWhite", "black" to "LauncherBlack", "line" to "LauncherLine", "blue" to "LauncherBlue", "theme" to "LauncherTheme")

    /**
     * The app icon the owner picked ("" = the original). After the app's data was cleared the
     * choice is gone but the launcher entry the system has on stays: read it back and keep it.
     */
    fun pickedIcon(ctx: Context): String = try {
        val prefs = ctx.getSharedPreferences("standalone_ui", Context.MODE_PRIVATE)
        val saved = prefs.getString("app_icon", null)
        if (saved != null) {
            saved
        } else {
            val pm = ctx.packageManager
            val pkg = AppLook::class.java.`package`?.name ?: ctx.packageName
            val found = ICON_ALIASES.firstOrNull { (_, alias) ->
                try {
                    pm.getComponentEnabledSetting(ComponentName(ctx.packageName, "$pkg.$alias")) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                } catch (_: Exception) {
                    false
                }
            }?.first ?: "default"
            prefs.edit().putString("app_icon", found).apply()
            found
        }
    } catch (_: Exception) {
        ""
    }

    /** The loading screen's icon for app icon [icon]: the same one the splash screen before it shows. */
    internal fun loadingIcon(icon: String): Int = when (icon) {
        "white" -> R.mipmap.sa_launcher_white
        "black" -> R.mipmap.sa_launcher_black
        "line" -> R.mipmap.sa_launcher_line
        "blue" -> R.mipmap.sa_launcher_blue
        "theme" -> R.mipmap.sa_launcher_theme
        else -> R.mipmap.ic_launcher
    }

    /** The splash theme for app icon [icon] and theme choice [mode]; 0 = the manifest's own. */
    internal fun splashTheme(icon: String, mode: String): Int {
        val dark = mode == "dark"
        val light = mode == "light"
        return when (icon) {
            "white" -> if (dark) R.style.Theme_PixelCallStreamer_SplashWhiteDark else if (light) R.style.Theme_PixelCallStreamer_SplashWhiteLight else R.style.Theme_PixelCallStreamer_SplashWhite
            "black" -> if (dark) R.style.Theme_PixelCallStreamer_SplashBlackDark else if (light) R.style.Theme_PixelCallStreamer_SplashBlackLight else R.style.Theme_PixelCallStreamer_SplashBlack
            "line" -> if (dark) R.style.Theme_PixelCallStreamer_SplashLineDark else if (light) R.style.Theme_PixelCallStreamer_SplashLineLight else R.style.Theme_PixelCallStreamer_SplashLine
            "blue" -> if (dark) R.style.Theme_PixelCallStreamer_SplashBlueDark else if (light) R.style.Theme_PixelCallStreamer_SplashBlueLight else R.style.Theme_PixelCallStreamer_SplashBlue
            "theme" -> if (dark) R.style.Theme_PixelCallStreamer_SplashThemeDark else if (light) R.style.Theme_PixelCallStreamer_SplashThemeLight else R.style.Theme_PixelCallStreamer_SplashTheme
            else -> if (dark) R.style.Theme_PixelCallStreamer_SplashDark else if (light) R.style.Theme_PixelCallStreamer_SplashLight else 0
        }
    }
}