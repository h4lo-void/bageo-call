// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context
import android.telephony.PhoneNumberUtils
import android.text.BidiFormatter
import android.text.TextDirectionHeuristics
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/** The words the live screens show for a [LiveState], in the owner's language. */
object LiveText {
    /** Name, else the number (kept left to right inside a right-to-left line), else "unknown" or "hidden". */
    fun callerTitle(ctx: Context, s: LiveState): String {
        val bidi = BidiFormatter.getInstance(s.rtl)
        if (s.callerName.isNotBlank()) return bidi.unicodeWrap(s.callerName)
        val number = formatNumber(s.callerNumber, s.region)
        if (number.isNotBlank()) return bidi.unicodeWrap(number, TextDirectionHeuristics.LTR)
        return LiveCallHub.label(ctx, if (s.kind == "hidden") "kind_hidden" else "ring_unknown")
    }

    /** "Mobile · Taiwan": the kind the agent could tell, and the region in the owner's language. */
    fun callerSubtitle(ctx: Context, s: LiveState): String {
        val parts = mutableListOf<String>()
        if (s.callerName.isNotBlank() && s.callerNumber.isNotBlank()) {
            parts += BidiFormatter.getInstance(s.rtl).unicodeWrap(formatNumber(s.callerNumber, s.region), TextDirectionHeuristics.LTR)
        }
        kindKey(s.kind)?.let { parts += LiveCallHub.label(ctx, it) }
        regionName(s.region, s.ownerLang)?.let { parts += it }
        return parts.joinToString(" · ")
    }

    fun kindKey(kind: String?): String? = when (kind) {
        "mobile" -> "kind_mobile"
        "landline" -> "kind_landline"
        "toll_free" -> "kind_toll_free"
        "premium" -> "kind_premium"
        "hidden" -> "kind_hidden"
        else -> null
    }

    fun regionName(region: String?, ownerLang: String): String? {
        val r = region?.trim()?.takeIf { it.length == 2 && it.all { c -> c.isLetter() } } ?: return null
        val name = Locale("", r.uppercase(Locale.ROOT)).getDisplayCountry(ownerLocale(ownerLang))
        return name.takeIf { it.isNotBlank() && !it.equals(r, ignoreCase = true) }
    }

    fun ownerLocale(lang: String): Locale = Locale.forLanguageTag(lang.ifBlank { "en" })

    /** When the last call was (the phone's time zone, the owner's date style) and what it was about. */
    fun lastCall(ctx: Context, s: LiveState): String {
        val last = s.last ?: return LiveCallHub.label(ctx, "last_none")
        val at = LiveHubCore.parseIso(last.atIso)?.let {
            try {
                DateTimeFormatter.ofLocalizedDateTime(FormatStyle.SHORT)
                    .withLocale(ownerLocale(s.ownerLang))
                    .withZone(ZoneId.systemDefault())
                    .format(Instant.ofEpochMilli(it))
            } catch (_: Exception) {
                null
            }
        }
        val text = last.text.trim()
        return listOfNotNull(at, text.takeIf { it.isNotEmpty() }).joinToString(" · ")
    }

    /** Use hours for long calls and keep the digits in logical order. */
    fun clock(ms: Long): String {
        val sec = (ms / 1000).coerceAtLeast(0)
        return if (sec >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", sec / 3600, sec / 60 % 60, sec % 60)
        else String.format(Locale.ROOT, "%02d:%02d", sec / 60, sec % 60)
    }

    fun verdictLine(v: LiveVerdict?): String {
        v ?: return ""
        return listOf(v.headline, v.advice.orEmpty()).filter { it.isNotBlank() }.joinToString(" · ")
    }

    /** The line a notification shows: the newest caller or AI line, translated when translating is on. */
    fun newestLine(s: LiveState): LiveLine? =
        s.lines.lastOrNull { (it.who == Who.CALLER || it.who == Who.AI) && it.text.isNotBlank() }

    fun shownText(s: LiveState, l: LiveLine): String =
        if (s.translateActive && !s.translateDismissed && !l.tr.isNullOrBlank()) l.tr else l.text

    private fun formatNumber(number: String, region: String?): String {
        if (number.isBlank()) return ""
        return try {
            PhoneNumberUtils.formatNumber(number, region?.uppercase(Locale.ROOT) ?: "") ?: number
        } catch (_: Exception) {
            number
        }
    }
}
