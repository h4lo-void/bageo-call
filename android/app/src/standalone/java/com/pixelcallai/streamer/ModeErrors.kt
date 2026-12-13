// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context

/**
 * Why the last switch between AI answering and a normal phone went wrong, for the page: a
 * code it shows in its own words (`mode_error_code`, with `mode_error_arg` for [DND_MODE]),
 * and a short sentence in the app's language for a page that does not know the code yet.
 */
object ModeErrors {
    const val NO_MODULE = "no_module"
    const val IN_CALL = "in_call"
    const val BUSY = "busy"
    const val SAVE = "save_failed"
    const val DIALER = "dialer_failed"
    const val SCREENING = "screening_failed"
    const val DND = "dnd_failed"
    /** A Do Not Disturb mode of the owner's own stays on; its name is the argument. */
    const val DND_MODE = "dnd_mode"
    /** The ring volume stayed low after a switch to a normal phone. */
    const val VOLUME = "volume_low"
    const val OTHER = "other"

    /** The code for [PhoneModeManager.Result.error] [error] ([dndMode]: the mode left on, if any). */
    fun code(error: String, dndMode: String): String = when (error) {
        PhoneModeManager.ERR_NO_ROOT -> NO_MODULE
        PhoneModeManager.ERR_IN_CALL -> IN_CALL
        PhoneModeManager.ERR_BUSY -> BUSY
        PhoneModeManager.ERR_SAVE -> SAVE
        PhoneModeManager.ERR_DIALER -> DIALER
        PhoneModeManager.ERR_SCREENING -> SCREENING
        PhoneModeManager.ERR_DND -> if (dndMode.isNotEmpty()) DND_MODE else DND
        PhoneModeManager.ERR_VOLUME -> VOLUME
        else -> OTHER
    }

    /** The sentence for [code] in [ctx]'s language ([arg]: the mode name of [DND_MODE]). */
    fun text(ctx: Context, code: String, arg: String = ""): String = when (code) {
        DND_MODE -> ctx.getString(R.string.sa_mode_err_dnd_mode, arg)
        else -> ctx.getString(
            when (code) {
                NO_MODULE -> R.string.sa_mode_err_no_module
                IN_CALL -> R.string.sa_mode_err_in_call
                BUSY -> R.string.sa_mode_err_busy
                SAVE -> R.string.sa_mode_err_save
                DIALER -> R.string.sa_mode_err_dialer
                SCREENING -> R.string.sa_mode_err_screening
                DND -> R.string.sa_mode_err_dnd
                VOLUME -> R.string.sa_mode_err_volume
                else -> R.string.sa_mode_err_other
            },
        )
    }
}
