// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context

/** No-op stub for the `bridge` flavor (no live preview there). */
@Suppress("UNUSED_PARAMETER")
object LiveTranslatorDevice {
    fun translate(ctx: Context, target: String, lines: List<Pair<Int, String>>): List<Pair<Int, String>> = emptyList()
}
