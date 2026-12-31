// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.util.AtomicFile
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException

/**
 * Forwarding of received texts, only while the owner has `sms_forward` on: each text waits
 * in an app-private queue until the Bageo inside the app has passed it to a notification
 * channel ([SmsForwardJob]). It never touches calls, the ringer or Do Not Disturb, so it
 * works the same on an AI phone and a normal phone.
 */
object SmsForward {
    private const val TAG = "SmsForward"
    private const val QUEUE_FILE = "sms_forward_queue.json"
    private const val JOB_ID = 0x534D53
    private const val BACKOFF_MS = 30_000L

    /** Guards the queue file and [sending]. */
    val lock = Any()

    /** The run of [SmsForwardJob] working through the queue; scheduling again would stop it. */
    var sending: Any? = null

    /** The switch as the agent saved it; null when the file is there but cannot be read now. */
    fun enabled(ctx: Context): Boolean? {
        val file = File(EmbeddedAgent.dataDir(ctx), "config/settings.json")
        return try {
            SmsForwardQueue.enabledIn(if (file.exists()) file.readText(Charsets.UTF_8) else null)
        } catch (e: Exception) {
            Log.w(TAG, "settings not read: ${e.javaClass.simpleName}")
            null
        }
    }

    private fun queueFile(ctx: Context) =
        AtomicFile(File(ctx.applicationContext.createDeviceProtectedStorageContext().filesDir, QUEUE_FILE))

    fun load(ctx: Context): List<SmsForwardQueue.Item> = try {
        val list = JSONArray(String(queueFile(ctx).readFully(), Charsets.UTF_8))
        (0 until list.length()).map { i ->
            val o = list.getJSONObject(i)
            SmsForwardQueue.Item(
                id = o.getString("id"),
                from = o.optString("from"),
                text = o.optString("text"),
                receivedMs = o.optLong("received_ms"),
                subId = o.optInt("sub_id", -1),
                queuedMs = o.optLong("queued_ms"),
            )
        }
    } catch (_: FileNotFoundException) {
        emptyList()
    } catch (e: Exception) {
        Log.w(TAG, "queue not read: ${e.javaClass.simpleName}")
        emptyList()
    }

    fun save(ctx: Context, items: List<SmsForwardQueue.Item>) {
        val file = queueFile(ctx)
        if (items.isEmpty()) {
            file.delete()
            return
        }
        val list = JSONArray()
        for (item in items) {
            list.put(
                JSONObject()
                    .put("id", item.id)
                    .put("from", item.from)
                    .put("text", item.text)
                    .put("received_ms", item.receivedMs)
                    .put("sub_id", item.subId)
                    .put("queued_ms", item.queuedMs),
            )
        }
        var out: java.io.FileOutputStream? = null
        try {
            out = file.startWrite()
            out.write(list.toString().toByteArray(Charsets.UTF_8))
            file.finishWrite(out)
        } catch (e: Exception) {
            out?.let { file.failWrite(it) }
            Log.w(TAG, "queue not saved: ${e.javaClass.simpleName}")
        }
    }

    /** Queue one received text; nothing is written while the switch is off. Not on the main thread. */
    fun accept(ctx: Context, from: String, text: String, sentMs: Long, subId: Int) {
        var on = enabled(ctx)
        for (i in 1..3) {
            if (on != null) break
            Thread.sleep(300)
            on = enabled(ctx)
        }
        if (on != true) {
            resume(ctx)
            return
        }
        val now = System.currentTimeMillis()
        val item = SmsForwardQueue.Item(
            id = SmsForwardQueue.id(from, text, sentMs, subId),
            from = from,
            text = text,
            receivedMs = now,
            subId = subId,
            queuedMs = now,
        )
        synchronized(lock) {
            val added = SmsForwardQueue.add(load(ctx), item, now)
            if (added.dropped > 0) Log.w(TAG, "queue full or too old: dropped ${added.dropped}")
            save(ctx, added.items)
        }
        schedule(ctx)
    }

    /**
     * After a settings change, or when the app comes on screen: switched off empties the
     * queue; texts still waiting are scheduled again (a force stop cancels the job).
     */
    fun resume(ctx: Context) {
        val on = enabled(ctx) ?: return
        val waiting = synchronized(lock) {
            if (!on) save(ctx, emptyList())
            on && load(ctx).isNotEmpty()
        }
        val jobs = ctx.getSystemService(JobScheduler::class.java) ?: return
        if (!on) {
            jobs.cancel(JOB_ID)
        } else if (waiting && jobs.getPendingJob(JOB_ID) == null) {
            schedule(ctx)
        }
    }

    private fun schedule(ctx: Context) {
        synchronized(lock) {
            if (sending != null) return
            val jobs = ctx.getSystemService(JobScheduler::class.java) ?: return
            fun job(expedited: Boolean): JobInfo {
                val builder = JobInfo.Builder(JOB_ID, ComponentName(ctx, SmsForwardJob::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .setBackoffCriteria(BACKOFF_MS, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                    .setPersisted(true)
                if (expedited && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) builder.setExpedited(true)
                return builder.build()
            }
            fun start(expedited: Boolean): Boolean = try {
                jobs.schedule(job(expedited)) == JobScheduler.RESULT_SUCCESS
            } catch (e: RuntimeException) {
                Log.w(TAG, "job refused: ${e.javaClass.simpleName}")
                false
            }
            // Out of expedited quota: an ordinary job, which Android may run later.
            if (!start(true) && !start(false)) Log.w(TAG, "job not scheduled")
        }
    }
}
