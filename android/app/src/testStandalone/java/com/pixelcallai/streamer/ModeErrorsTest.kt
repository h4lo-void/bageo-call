// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Test

class ModeErrorsTest {
    @Test
    fun switchErrorsBecomeTheCodesThePageKnows() {
        assertEquals(ModeErrors.NO_MODULE, ModeErrors.code(PhoneModeManager.ERR_NO_ROOT, ""))
        assertEquals(ModeErrors.IN_CALL, ModeErrors.code(PhoneModeManager.ERR_IN_CALL, ""))
        assertEquals(ModeErrors.BUSY, ModeErrors.code(PhoneModeManager.ERR_BUSY, ""))
        assertEquals(ModeErrors.SAVE, ModeErrors.code(PhoneModeManager.ERR_SAVE, ""))
        assertEquals(ModeErrors.DIALER, ModeErrors.code(PhoneModeManager.ERR_DIALER, ""))
        assertEquals(ModeErrors.SCREENING, ModeErrors.code(PhoneModeManager.ERR_SCREENING, ""))
        assertEquals(ModeErrors.DND, ModeErrors.code(PhoneModeManager.ERR_DND, ""))
        assertEquals(ModeErrors.DND_MODE, ModeErrors.code(PhoneModeManager.ERR_DND, "Bedtime"))
        assertEquals(ModeErrors.VOLUME, ModeErrors.code(PhoneModeManager.ERR_VOLUME, ""))
        assertEquals(ModeErrors.OTHER, ModeErrors.code(PhoneModeManager.ERR_FAILED, ""))
        assertEquals(ModeErrors.OTHER, ModeErrors.code(PhoneModeManager.ERR_INVALID_MODE, ""))
        assertEquals(ModeErrors.OTHER, ModeErrors.code("something new", ""))
    }

    @Test
    fun loadingScreenShowsThePickedIcon() {
        assertEquals(R.mipmap.sa_launcher_blue, AppLook.loadingIcon("blue"))
        assertEquals(R.mipmap.sa_launcher_white, AppLook.loadingIcon("white"))
        assertEquals(R.mipmap.sa_launcher_black, AppLook.loadingIcon("black"))
        assertEquals(R.mipmap.sa_launcher_line, AppLook.loadingIcon("line"))
        assertEquals(R.mipmap.sa_launcher_theme, AppLook.loadingIcon("theme"))
        assertEquals(R.drawable.ic_bageo_bird, AppLook.loadingIcon(""))
        assertEquals(R.drawable.ic_bageo_bird, AppLook.loadingIcon("default"))
    }
}
