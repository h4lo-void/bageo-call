// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Any app can open the main screen: only a plain start reaches the call service from there. */
class LaunchIntentTest {
    @Test
    fun a_start_is_passed_on_to_the_service() {
        assertEquals(CallAudioService.ACTION_START, launchServiceAction(CallAudioService.ACTION_START))
    }

    @Test
    fun the_test_connection_and_other_service_actions_are_not() {
        assertNull(launchServiceAction(CallAudioService.ACTION_SMOKE_CONNECT))
        assertNull(launchServiceAction(CallAudioService.ACTION_STOP))
        assertNull(launchServiceAction(CallAudioService.ACTION_SET_ENABLED))
    }

    @Test
    fun an_ordinary_launch_sends_nothing() {
        assertNull(launchServiceAction(Intent.ACTION_MAIN))
        assertNull(launchServiceAction(""))
        assertNull(launchServiceAction(null))
    }
}
