// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.job.JobParameters
import android.app.job.JobService
import android.content.Context
import android.os.SystemClock
import android.util.Log
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Hands the queued texts, oldest first, to the Bageo inside the app and drops each one it
 * answers `ok`. The first failure ends the run; Android runs it again with a growing wait,
 * also after a restart, and only with a network.
 */
class SmsForwardJob : JobService() {
    /** Set once this run is to stop. Each run has its own: a stopped one may still wait for an answer. */
    private var stop: AtomicBoolean? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val mine = AtomicBoolean(false)
        stop = mine
        synchronized(SmsForward.lock) { SmsForward.sending = mine }
        val app = applicationContext
        Thread({ run(app, params, mine) }, "bageo-sms-forward").start()
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        stop?.let {
            it.set(true)
            done(it)
        }
        return true
    }

    /** [mine] sends no more; a newer run keeps its mark. */
    private fun done(mine: AtomicBoolean) {
        synchronized(SmsForward.lock) { if (SmsForward.sending === mine) SmsForward.sending = null }
    }

    private fun run(ctx: Context, params: JobParameters, mine: AtomicBoolean) {
        var retry = true
        try {
            while (!mine.get()) {
                val on = SmsForward.enabled(ctx) ?: break
                val item = synchronized(SmsForward.lock) {
                    val items = if (on) {
                        SmsForwardQueue.prune(SmsForward.load(ctx), System.currentTimeMillis())
                    } else {
                        emptyList()
                    }
                    SmsForward.save(ctx, items)
                    // Cleared with the last look at the queue: a text that lands now schedules again.
                    if (items.isEmpty()) done(mine)
                    items.firstOrNull()
                }
                if (item == null) {
                    retry = false
                    break
                }
                if (!deliver(ctx, item, mine)) break
                synchronized(SmsForward.lock) {
                    SmsForward.save(ctx, SmsForwardQueue.remove(SmsForward.load(ctx), item.id))
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "forward failed: ${e.javaClass.simpleName}")
        } finally {
            done(mine)
        }
        if (!mine.get()) jobFinished(params, retry)
    }

    private fun deliver(ctx: Context, item: SmsForwardQueue.Item, mine: AtomicBoolean): Boolean {
        if (!EmbeddedAgent.ensureStarted(ctx)) return false
        val body = JSONObject()
            .put("type", "incoming_sms")
            .put("id", item.id)
            .put("from", item.from)
            .put("to", simName(ctx, item.subId))
            .put("text", item.text)
            .put("received_ms", item.receivedMs)
            .put("sub_id", item.subId)
            .toString()
            .toByteArray(Charsets.UTF_8)
        val deadline = SystemClock.elapsedRealtime() + START_WAIT_MS
        while (!EmbeddedAgent.status().ready) {
            if (mine.get() || SystemClock.elapsedRealtime() > deadline) return false
            Thread.sleep(500)
        }
        val res = EmbeddedAgent.http(
            "POST",
            "/calls/api/sms/forward",
            mapOf("X-Bageo-Console" to "1", "Content-Type" to "application/json"),
            body,
        ) ?: return false
        if (!res.ok) return false
        return JSONObject(String(res.body, Charsets.UTF_8)).optBoolean("ok", false)
    }

    /** The receiving SIM's number, else its name; "" when unknown. */
    private fun simName(ctx: Context, subId: Int): String {
        val sims = SimList.read(ctx) ?: return ""
        for (i in 0 until sims.length()) {
            val sim = sims.optJSONObject(i) ?: continue
            if (sim.optInt("sub_id", -1) == subId) {
                return sim.optString("number").ifEmpty { sim.optString("carrier") }
            }
        }
        return ""
    }

    private companion object {
        const val TAG = "SmsForward"
        const val START_WAIT_MS = 30_000L
    }
}
