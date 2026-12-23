// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.res.Configuration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppLookTest {
    /** A phone opened sideways: wider than it will be after a turn to portrait. */
    private fun landscape() = AppLook.LookConfig(
        orientation = Configuration.ORIENTATION_LANDSCAPE,
        screenWidthDp = 923,
        screenHeightDp = 411,
        smallestScreenWidthDp = 411,
        screenLayout = Configuration.SCREENLAYOUT_SIZE_NORMAL or Configuration.SCREENLAYOUT_LONG_NO,
        densityDpi = 420,
        fontScale = 1.15f,
        uiMode = Configuration.UI_MODE_TYPE_NORMAL or Configuration.UI_MODE_NIGHT_NO,
    )

    @Test
    fun lookOverrideDoesNotPinTheLaunchScreenSize() {
        val over = AppLook.lookOverride(landscape(), "auto", "zh-TW")
        assertEquals("zh-TW", over!!.localeTag)
        assertEquals(0, over.uiMode)
        assertEquals(Configuration.ORIENTATION_UNDEFINED, over.orientation)
        assertEquals(Configuration.SCREEN_WIDTH_DP_UNDEFINED, over.screenWidthDp)
        assertEquals(Configuration.SCREEN_HEIGHT_DP_UNDEFINED, over.screenHeightDp)
        assertEquals(Configuration.SMALLEST_SCREEN_WIDTH_DP_UNDEFINED, over.smallestScreenWidthDp)
        assertEquals(Configuration.DENSITY_DPI_UNDEFINED, over.densityDpi)
        assertEquals(Configuration.SCREENLAYOUT_UNDEFINED, over.screenLayout)
        assertEquals(0f, over.fontScale)
        assertFalse(over.pinsDisplaySize())
        assertTrue(landscape().pinsDisplaySize())
    }

    @Test
    fun explicitThemePinsNightModeOnly() {
        val dark = AppLook.lookOverride(landscape(), "dark", "")!!
        assertEquals(Configuration.UI_MODE_NIGHT_YES, dark.uiMode and Configuration.UI_MODE_NIGHT_MASK)
        assertEquals(Configuration.UI_MODE_TYPE_NORMAL, dark.uiMode and Configuration.UI_MODE_TYPE_MASK)
        assertEquals("", dark.localeTag)
        assertFalse(dark.pinsDisplaySize())

        val lightFromDark = landscape().copy(
            uiMode = Configuration.UI_MODE_TYPE_NORMAL or Configuration.UI_MODE_NIGHT_YES,
        )
        val light = AppLook.lookOverride(lightFromDark, "light", "zh-TW")!!
        assertEquals(Configuration.UI_MODE_NIGHT_NO, light.uiMode and Configuration.UI_MODE_NIGHT_MASK)
        assertEquals("zh-TW", light.localeTag)
        assertEquals(Configuration.SCREEN_WIDTH_DP_UNDEFINED, light.screenWidthDp)
        assertEquals(Configuration.ORIENTATION_UNDEFINED, light.orientation)
    }

    @Test
    fun followingThePhoneDoesNotWrap() {
        assertNull(AppLook.lookOverride(landscape(), "auto", ""))
        assertNull(AppLook.lookOverride(landscape(), "auto", "   "))
        assertNull(AppLook.lookOverride(landscape(), "other", ""))
        assertNull(AppLook.lookOverride(landscape(), "auto", "!!!"))
    }
}
