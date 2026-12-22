// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import org.json.JSONObject

/** No-op stub for the `bridge` flavor: no calendar there, and no capability reported. */
@Suppress("UNUSED_PARAMETER")
object PhoneCalendar {
    fun capability(ctx: Context): String? = null

    fun handle(ctx: Context, obj: JSONObject, reply: (JSONObject) -> Unit) {}

    fun replay(reply: (JSONObject) -> Unit) {}
}
