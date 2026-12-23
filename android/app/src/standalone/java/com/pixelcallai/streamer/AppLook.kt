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

    /**
     * Display fields of a configuration. [lookOverride] must not copy these into the
     * context the activity keeps: that context is not rebuilt on rotation.
     */
    internal data class LookConfig(
        val orientation: Int = Configuration.ORIENTATION_UNDEFINED,
        val screenWidthDp: Int = Configuration.SCREEN_WIDTH_DP_UNDEFINED,
        val screenHeightDp: Int = Configuration.SCREEN_HEIGHT_DP_UNDEFINED,
        val smallestScreenWidthDp: Int = Configuration.SMALLEST_SCREEN_WIDTH_DP_UNDEFINED,
        val screenLayout: Int = Configuration.SCREENLAYOUT_UNDEFINED,
        val densityDpi: Int = Configuration.DENSITY_DPI_UNDEFINED,
        val fontScale: Float = 0f,
        val uiMode: Int = Configuration.UI_MODE_TYPE_UNDEFINED,
        val localeTag: String = "",
    ) {
        /** True when a later configuration change cannot update the display size. */
        fun pinsDisplaySize(): Boolean =
            orientation != Configuration.ORIENTATION_UNDEFINED ||
                screenWidthDp != Configuration.SCREEN_WIDTH_DP_UNDEFINED ||
                screenHeightDp != Configuration.SCREEN_HEIGHT_DP_UNDEFINED ||
                smallestScreenWidthDp != Configuration.SMALLEST_SCREEN_WIDTH_DP_UNDEFINED ||
                densityDpi != Configuration.DENSITY_DPI_UNDEFINED ||
                fontScale != 0f ||
                screenLayout and Configuration.SCREENLAYOUT_SIZE_MASK != 0 ||
                screenLayout and Configuration.SCREENLAYOUT_LONG_MASK != 0
    }

    /**
     * Night mode and locale only. [current] is the configuration at wrap time (often
     * landscape). Its screen size must not be returned: [Context.createConfigurationContext]
     * reapplies every defined field on top of later display changes, so a copied width
     * stays for the life of the activity.
     */
    internal fun lookOverride(current: LookConfig, mode: String, languageTag: String): LookConfig? {
        val night = when (mode) {
            "dark" -> Configuration.UI_MODE_NIGHT_YES
            "light" -> Configuration.UI_MODE_NIGHT_NO
            else -> 0
        }
        val tag = languageTag.trim()
        val localeOk = tag.isNotEmpty() && Locale.forLanguageTag(tag).language.isNotEmpty()
        if (night == 0 && !localeOk) return null
        val uiMode = if (night == 0) {
            0
        } else {
            (current.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
        }
        return LookConfig(uiMode = uiMode, localeTag = if (localeOk) tag else "")
    }

    /**
     * [base] with the app's language and (when it is not "auto") dark or light applied.
     *
     * Only those fields are overridden. The activity handles orientation and screen
     * size itself, so the WebView is not recreated and its page draft stays. Native
     * `<select>` and date/time windows read this context's display metrics when they
     * open. A full configuration copy would pin the launch size; after a landscape
     * start turned portrait the window is wider than the screen and the end button
     * sits off the right edge.
     */
    fun wrap(base: Context): Context {
        return try {
            val current = base.resources.configuration
            val spec = lookOverride(
                LookConfig(
                    orientation = current.orientation,
                    screenWidthDp = current.screenWidthDp,
                    screenHeightDp = current.screenHeightDp,
                    smallestScreenWidthDp = current.smallestScreenWidthDp,
                    screenLayout = current.screenLayout,
                    densityDpi = current.densityDpi,
                    fontScale = current.fontScale,
                    uiMode = current.uiMode,
                ),
                Prefs.appThemeMode(base),
                Prefs.appLanguage(base),
            ) ?: return base
            // Fresh configuration: unset display fields keep following the screen.
            // setLayoutDirection writes only the direction bits, not the size bits.
            val cfg = Configuration()
            if (spec.uiMode != 0) cfg.uiMode = spec.uiMode
            if (spec.localeTag.isNotEmpty()) {
                val locale = Locale.forLanguageTag(spec.localeTag)
                cfg.setLocale(locale)
                cfg.setLayoutDirection(locale)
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