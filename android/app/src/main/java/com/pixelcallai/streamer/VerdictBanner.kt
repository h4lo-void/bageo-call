// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

/**
 * The short label on the call that is on now: possible scam, possible sales, or
 * the Stall list. Closed for this call only. A softer label stays closed; scam
 * shows once more. The next call starts clear.
 */
object VerdictBanner {
    const val SCAM = "scam"
    const val SALES = "sales"
    const val STALL = "stall_list"

    data class Snap(val callId: String, val tag: String)

    private val lock = Any()
    private var current: Snap? = null
    private val dismissed = HashMap<String, String>()

    /** Tag codes the console uses. Empty when this judgement is not a label. */
    fun tagOf(kind: String, source: String, typology: String, released: Boolean): String {
        if (released) return ""
        if (kind == SCAM) return SCAM
        if (source == STALL || typology == "contact_stall_list") return STALL
        if (kind == SALES) return SALES
        return ""
    }

    /** True when [tag] should still be on screen after [dismissed] was closed. */
    fun showAfterDismiss(dismissed: String?, tag: String): Boolean {
        if (tag.isEmpty()) return false
        if (dismissed.isNullOrEmpty()) return true
        if (dismissed == SCAM) return false
        return tag == SCAM
    }

    fun offer(callId: String, tag: String) {
        if (callId.isEmpty()) return
        synchronized(lock) {
            current = if (tag.isEmpty()) null else Snap(callId, tag)
        }
    }

    fun dismiss(callId: String, tag: String) {
        if (callId.isEmpty() || tag.isEmpty()) return
        synchronized(lock) { dismissed[callId] = tag }
    }

    /** Drop the label. A closed label for a finished call is forgotten with it. */
    fun clear() {
        synchronized(lock) {
            current?.let { dismissed.remove(it.callId) }
            current = null
        }
    }

    fun visible(): Snap? {
        synchronized(lock) {
            val snap = current ?: return null
            val hid = dismissed[snap.callId]
            return if (showAfterDismiss(hid, snap.tag)) snap else null
        }
    }
}
