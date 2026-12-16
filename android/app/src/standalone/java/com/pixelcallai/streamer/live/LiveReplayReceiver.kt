// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.pixelcallai.streamer.BuildConfig
import org.json.JSONObject
import java.io.File

/**
 * Plays the golden event file into [LiveCallHub], so the preview, the notice and the floating
 * window can be checked on a phone without a call or a newer agent. Not exported: only the
 * system or root can send it (`am broadcast -n …/.live.LiveReplayReceiver` under `su`). Does
 * nothing unless this is a debug build or the flag file exists; reads fixed paths only.
 *
 * Extras: `call` (one call id of the file; default every call in order), `gap_ms` (between
 * events, default 1200), `notice` (opt in to one local_notice selected by call; no callback),
 * `preview` (default true: show the ring preview even when its setting
 * is off). A replayed call has no phone call behind it: its buttons only act on the screens.
 */
class LiveReplayReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (!BuildConfig.STANDALONE) return
        val de = context.createDeviceProtectedStorageContext()
        val flags = listOf(File(FLAG_TMP), File(de.filesDir, "live_replay/$FLAG_NAME"))
        if (!BuildConfig.DEBUG && flags.none { canSee(it) }) {
            Log.w(TAG, "replay off: no flag file")
            return
        }
        val file = listOf(File(GOLDEN_TMP), File(de.filesDir, "live_replay/$GOLDEN_NAME")).firstOrNull { canRead(it) }
        if (file == null) {
            Log.w(TAG, "replay: golden file not readable")
            return
        }
        val lines = try {
            file.readLines(Charsets.UTF_8).filter { it.isNotBlank() }.take(MAX_LINES)
        } catch (e: Exception) {
            Log.w(TAG, "replay: golden file not read: ${e.javaClass.simpleName}")
            return
        }
        val only = intent.getStringExtra("call")?.takeIf { it.isNotBlank() }
        val gap = intent.getLongExtra("gap_ms", DEFAULT_GAP_MS).coerceIn(50L, 10_000L)
        val preview = intent.getBooleanExtra("preview", true)
        val skipPromote = intent.getBooleanExtra("skip_promote", false)
        val picked = lines.filter { only == null || callOf(it) == only }
        if (intent.getBooleanExtra("notice", false)) {
            if (only == null || picked.size != 1) return
            val frame = runCatching { JSONObject(picked.single()) }.getOrNull() ?: return
            if (frame.optString("type") != "local_notice") return
            // No dial target or real call detail link on a simulated notification.
            frame.remove("caller_id")
            frame.remove("call_id")
            LocalNotices.show(context.applicationContext, frame, replay = true)
            return
        }
        Log.i(TAG, "replay start events=${picked.size} gap_ms=$gap skip_promote=$skipPromote")
        schedule(context.applicationContext, picked, gap, preview, skipPromote)
    }

    private fun schedule(ctx: Context, lines: List<String>, gap: Long, preview: Boolean, skipPromote: Boolean) {
        val main = Handler(Looper.getMainLooper())
        var at = 0L
        for (line in lines) {
            main.postDelayed({ LiveCallHub.replayFrame(ctx, line, preview, skipPromote) }, at)
            // A ring stays up as long as it would ring, so the ring preview can be looked at.
            at += if (line.contains("\"t\":\"ring\"")) {
                ringMsOf(line, preview).coerceAtLeast(gap)
            } else {
                gap
            }
        }
        main.postDelayed({ Log.i(TAG, "replay done") }, at)
    }

    private fun callOf(line: String): String? = LiveJson.parse(line)
        ?.let { it as? LiveJson.Obj }
        ?.let { (it.map["call"] as? LiveJson.Str)?.value }

    /** The preview's ring time when it is shown, else the agent's (`ai_after_ms`). */
    private fun ringMsOf(line: String, preview: Boolean): Long {
        if (preview) return LiveFrames.RING_PREVIEW_SECS_DEFAULT * 1000L
        val o = LiveJson.parse(line) as? LiveJson.Obj ?: return 0L
        return (o.map["ai_after_ms"] as? LiveJson.Num)?.raw?.toLongOrNull() ?: 0L
    }

    private fun canSee(f: File): Boolean = try {
        f.exists()
    } catch (_: Exception) {
        false
    }

    private fun canRead(f: File): Boolean = try {
        f.isFile && f.canRead()
    } catch (_: Exception) {
        false
    }

    private companion object {
        const val TAG = "LiveReplay"
        const val FLAG_NAME = "bageo_live_replay_on"
        const val FLAG_TMP = "/data/local/tmp/$FLAG_NAME"
        const val GOLDEN_NAME = "live_events.golden.jsonl"
        const val GOLDEN_TMP = "/data/local/tmp/$GOLDEN_NAME"
        const val DEFAULT_GAP_MS = 1_200L
        const val MAX_LINES = 400
    }
}
