// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.io.File
import java.security.MessageDigest

/** The parts of [SmsRilHook] that need neither Android nor Xposed. */
internal object SmsCapture {
    /** `destPort` of a regular text (not a data SMS, not a WAP push). */
    const val NO_PORT = -1

    /** The queue folder in the phone app's device-encrypted cache, and its "already queued" marks. */
    const val QUEUE_NAME = "pixel-sms-push"
    const val SEEN_NAME = "pixel-sms-seen"

    /** What one text is known by: the same parts give the same key, before and after the unlock. */
    fun pduKey(pdus: Array<*>): String {
        val raw = StringBuilder()
        for (p in pdus) {
            val bytes = p as? ByteArray ?: continue
            raw.append(bytes.size).append(':')
            for (b in bytes) raw.append(b.toInt() and 0xff).append(',')
        }
        return raw.toString()
    }

    /**
     * Why no text can be put in the queue folder [dir], or null when it can (or when it is
     * missing and will be made). Never names a text or a number.
     */
    fun queueProblem(dir: File): String? = when {
        dir.isDirectory -> if (dir.canWrite() && dir.canExecute()) null else QUEUE_NOT_WRITABLE
        dir.exists() -> "the queue path is not a folder"
        else -> null
    }

    const val QUEUE_NOT_WRITABLE =
        "the queue folder is not writable for the phone app (owner or mode wrong; the module sets it right at boot)"

    /** File name (without `.json`) of a text in the queue. */
    fun queueId(pduKey: String): String {
        val dig = MessageDigest.getInstance("SHA-256").digest(pduKey.toByteArray(Charsets.UTF_8))
        return dig.joinToString("") { "%02x".format(it) }.substring(0, 32)
    }

    /**
     * Texts already put in the queue, one empty file per text, so a text that comes by again
     * (dispatched after the unlock, or once more for the second broadcast) is not queued twice
     * even after the forwarder took the first file away.
     */
    class Seen(private val dir: File, private val keepMs: Long = KEEP_MS, private val max: Int = MAX) {
        fun has(id: String): Boolean = File(dir, id).exists()

        fun mark(id: String, nowMs: Long) {
            if (!dir.exists() && !dir.mkdirs()) return
            val f = File(dir, id)
            if (!f.exists()) f.createNewFile()
            f.setLastModified(nowMs)
            prune(nowMs)
        }

        private fun prune(nowMs: Long) {
            val all = dir.listFiles()?.filter { it.isFile } ?: return
            val live = ArrayList<File>(all.size)
            for (f in all) {
                if (nowMs - f.lastModified() > keepMs) f.delete() else live.add(f)
            }
            if (live.size > max) {
                live.sortedBy { it.lastModified() }.take(live.size - max).forEach { it.delete() }
            }
        }
    }

    const val KEEP_MS = 30L * 24 * 3600 * 1000
    const val MAX = 2000
}
