// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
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
     * Android 13+: the next cold start's splash screen uses the app's own theme (white or black
     * with the Bageo bird) instead of the phone's. Android 12: the splash follows the phone.
     */
    fun applySplashTheme(activity: Activity) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        try {
            val theme = when (Prefs.appThemeMode(activity)) {
                "dark" -> R.style.Theme_PixelCallStreamer_SplashDark
                "light" -> R.style.Theme_PixelCallStreamer_SplashLight
                else -> 0
            }
            activity.splashScreen.setSplashScreenTheme(theme)
        } catch (_: Exception) {
        }
    }
}