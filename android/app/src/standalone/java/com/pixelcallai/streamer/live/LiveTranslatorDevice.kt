// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context
import com.pixelcallai.streamer.OnDeviceTranslate

/** The phone's own translation for [LiveTranslator]. Lines in the owner's language come back empty. Blocking. */
object LiveTranslatorDevice {
    fun translate(ctx: Context, target: String, lines: List<Pair<Int, String>>): List<Pair<Int, String>> =
        OnDeviceTranslate.run(ctx, target, lines).lines
}
