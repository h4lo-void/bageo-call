// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Test

/** A missing TelecomManager is not a successful placeCall. */
class OutboundCallHelperTest {
    @Test
    fun a_missing_telecom_manager_is_not_success() {
        assertEquals(OutboundStep.TELECOM, outboundStep(defaultDialer = true, telecomPresent = true, callPhoneGranted = false))
        assertEquals(OutboundStep.TELECOM, outboundStep(defaultDialer = true, telecomPresent = true, callPhoneGranted = true))
        // Null TelecomManager: fall through to ACTION_CALL, do not report placeCall ok.
        assertEquals(OutboundStep.ACTION_CALL, outboundStep(defaultDialer = true, telecomPresent = false, callPhoneGranted = true))
        assertEquals(OutboundStep.REFUSE, outboundStep(defaultDialer = true, telecomPresent = false, callPhoneGranted = false))
    }

    @Test
    fun not_the_dialer_uses_action_call_only_with_permission() {
        assertEquals(OutboundStep.ACTION_CALL, outboundStep(defaultDialer = false, telecomPresent = true, callPhoneGranted = true))
        assertEquals(OutboundStep.ACTION_CALL, outboundStep(defaultDialer = false, telecomPresent = false, callPhoneGranted = true))
        assertEquals(OutboundStep.REFUSE, outboundStep(defaultDialer = false, telecomPresent = false, callPhoneGranted = false))
    }
}
