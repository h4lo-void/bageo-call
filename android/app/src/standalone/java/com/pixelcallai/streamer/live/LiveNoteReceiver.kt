// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.app.RemoteInput
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.CallAudioService

/**
 * Buttons of the live call notices: the reply box "Tell the AI" (RemoteInput) and the ring
 * preview's decline / let AI answer / answer. Each goes to [LiveCallHub.act], the same way as
 * the screens. The typed text is the owner's; it is never logged.
 */
class LiveNoteReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (!BuildConfig.STANDALONE) return
        val what = intent.getStringExtra(LiveIntents.EXTRA_DO).orEmpty()
        val note = if (what == LiveIntents.DO_NOTE) {
            RemoteInput.getResultsFromIntent(intent)?.getCharSequence(LiveIntents.KEY_NOTE)?.toString()
        } else {
            null
        }
        val action = LiveIntents.actionOf(what, note)
        val ok = action?.let { LiveCallHub.act(context, it) } ?: false
        Log.i(TAG, "notice button what=$what ok=$ok")
        // The reply box waits (a spinner) until its notice is posted again.
        if (what == LiveIntents.DO_NOTE) CallAudioService.refreshNotification(context)
    }

    private companion object {
        const val TAG = "LiveNoteReceiver"
    }
}
