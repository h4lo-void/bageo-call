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

    /**
     * The text of a message as the messages app writes it to the inbox: the parts as they
     * are, form feeds made line breaks (as Android's messaging app does). Nothing else is
     * changed, so the forwarder can compare the two copies character by character.
     */
    fun messageText(parts: String): String = parts.replace('\u000c', '\n')

    const val QUEUE_NOT_WRITABLE =
        "the queue folder is not writable for the phone app (owner or mode wrong; the module sets it right at boot)"

    /** File name (without `.json`) of a text in the queue. */
    fun queueId(pduKey: String): String {
        val dig = MessageDigest.getInstance("SHA-256").digest(pduKey.toByteArray(Charsets.UTF_8))
        return dig.joinToString("") { "%02x".format(it) }.substring(0, 32)
    }

    /**
     * Texts already put in the queue, one file per text, so a text that comes by again
     * (dispatched after the unlock, or once more for the second broadcast) is not queued twice
     * even after the forwarder took the first file away.
     *
     * A text taken before the first unlock ([held]) waits in Android's raw table and is
     * dispatched only when the phone is unlocked, which can be weeks later on a phone nobody
     * unlocks after a restart. Its mark says so (the file holds [HELD]) and stays until that
     * dispatch ([settle]) or [heldKeepMs]; extra marks beyond [max] are cleared plain ones first.
     */
    class Seen(
        private val dir: File,
        private val keepMs: Long = KEEP_MS,
        private val max: Int = MAX,
        private val heldKeepMs: Long = HELD_KEEP_MS,
    ) {
        /** A mark past its time counts as none (and is cleared), even when no new mark came since. */
        fun has(id: String, nowMs: Long = System.currentTimeMillis()): Boolean {
            val f = File(dir, id)
            if (!f.exists()) return false
            if (nowMs - f.lastModified() <= (if (isHeld(f)) heldKeepMs else keepMs)) return true
            f.delete()
            return false
        }

        fun mark(id: String, nowMs: Long, held: Boolean = false) {
            if (!dir.exists() && !dir.mkdirs()) return
            val f = File(dir, id)
            if (held) f.writeText(HELD) else if (!f.exists()) f.createNewFile()
            f.setLastModified(nowMs)
            prune(nowMs)
        }

        /** The held text [id] was dispatched after the unlock: from now on a plain mark. */
        fun settle(id: String, nowMs: Long) {
            val f = File(dir, id)
            if (!isHeld(f)) return
            f.writeText("")
            f.setLastModified(nowMs)
        }

        fun isHeld(id: String): Boolean = isHeld(File(dir, id))

        private fun isHeld(f: File): Boolean = f.isFile && f.length() > 0L

        private fun prune(nowMs: Long) {
            val all = dir.listFiles()?.filter { it.isFile } ?: return
            val live = ArrayList<File>(all.size)
            for (f in all) {
                val keep = if (isHeld(f)) heldKeepMs else keepMs
                if (nowMs - f.lastModified() > keep) f.delete() else live.add(f)
            }
            if (live.size > max) {
                live.sortedWith(compareBy<File>({ isHeld(it) }, { it.lastModified() }))
                    .take(live.size - max)
                    .forEach { it.delete() }
            }
        }
    }

    const val KEEP_MS = 30L * 24 * 3600 * 1000
    const val HELD_KEEP_MS = 400L * 24 * 3600 * 1000
    const val MAX = 2000
    const val HELD = "held"
}
