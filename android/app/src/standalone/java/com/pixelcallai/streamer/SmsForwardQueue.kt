// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.security.MessageDigest

/** The rules of the text forwarding queue ([SmsForward]); no Android types. */
object SmsForwardQueue {
    const val MAX_ITEMS = 100
    const val MAX_AGE_MS = 3 * 24 * 60 * 60 * 1000L

    data class Item(
        /** The same for the same text however often Android hands it over. */
        val id: String,
        val from: String,
        val text: String,
        val receivedMs: Long,
        val subId: Int,
        val queuedMs: Long,
    )

    data class Added(val items: List<Item>, val dropped: Int)

    /** The parts of one long text, in order, as `(sender, body)`. */
    fun merge(parts: List<Pair<String, String>>): Pair<String, String> =
        parts.firstOrNull { it.first.isNotEmpty() }?.first.orEmpty() to parts.joinToString("") { it.second }

    fun id(from: String, text: String, sentMs: Long, subId: Int): String {
        val digest = MessageDigest.getInstance("SHA-256")
        digest.update("$sentMs\u0000$subId\u0000$from\u0000$text".toByteArray(Charsets.UTF_8))
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    fun prune(items: List<Item>, now: Long): List<Item> = items.filter { now - it.queuedMs < MAX_AGE_MS }

    /** Over the limit or too old, the oldest go first; [Added.dropped] counts them. */
    fun add(items: List<Item>, item: Item, now: Long): Added {
        val kept = prune(items, now)
        val all = if (kept.any { it.id == item.id }) kept else kept + item
        val result = all.takeLast(MAX_ITEMS)
        return Added(result, items.size - kept.size + all.size - result.size)
    }

    fun remove(items: List<Item>, id: String): List<Item> = items.filter { it.id != id }

    private val ON = Regex("\"sms_forward\"\\s*:\\s*true\\b")

    /** `sms_forward` in the agent's settings.json; a file without it (or no file) is off. */
    fun enabledIn(settingsText: String?): Boolean = settingsText != null && ON.containsMatchIn(settingsText)
}
