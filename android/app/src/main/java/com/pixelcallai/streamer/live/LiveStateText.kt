// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context
import android.telephony.PhoneNumberUtils
import android.text.BidiFormatter
import android.text.TextDirectionHeuristics
import android.text.TextUtils
import android.view.View
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/**
 * Standard phone number formatting for caller display across all countries.
 *
 * Uses Android's [PhoneNumberUtils.formatNumber] (backed by libphonenumber) with a valid
 * country ISO derived from the number's calling code or caller region, and applies a
 * deterministic E.164 / national formatter when running on JVM (unit tests) or when Android
 * returns null / leaves the national digits ungrouped (such as 7-digit "+1 5550100").
 */
object PhoneNumberFormat {
    private val CALLING_CODE_ISO = mapOf(
        "1" to "US",
        "7" to "RU",
        "20" to "EG",
        "27" to "ZA",
        "30" to "GR",
        "31" to "NL",
        "32" to "BE",
        "33" to "FR",
        "34" to "ES",
        "36" to "HU",
        "39" to "IT",
        "40" to "RO",
        "41" to "CH",
        "43" to "AT",
        "44" to "GB",
        "45" to "DK",
        "46" to "SE",
        "47" to "NO",
        "48" to "PL",
        "49" to "DE",
        "51" to "PE",
        "52" to "MX",
        "54" to "AR",
        "55" to "BR",
        "56" to "CL",
        "57" to "CO",
        "60" to "MY",
        "61" to "AU",
        "62" to "ID",
        "63" to "PH",
        "64" to "NZ",
        "65" to "SG",
        "66" to "TH",
        "81" to "JP",
        "82" to "KR",
        "84" to "VN",
        "86" to "CN",
        "90" to "TR",
        "91" to "IN",
        "92" to "PK",
        "94" to "LK",
        "95" to "MM",
        "98" to "IR",
        "212" to "MA",
        "234" to "NG",
        "254" to "KE",
        "351" to "PT",
        "353" to "IE",
        "354" to "IS",
        "358" to "FI",
        "359" to "BG",
        "370" to "LT",
        "371" to "LV",
        "372" to "EE",
        "380" to "UA",
        "381" to "RS",
        "385" to "HR",
        "386" to "SI",
        "420" to "CZ",
        "421" to "SK",
        "852" to "HK",
        "853" to "MO",
        "855" to "KH",
        "856" to "LA",
        "880" to "BD",
        "886" to "TW",
        "966" to "SA",
        "971" to "AE",
        "972" to "IL",
        "977" to "NP",
    )

    fun format(
        raw: String,
        region: String? = null,
        fallbackCountry: String? = null,
        systemFormatter: ((number: String, countryIso: String) -> String?)? = null,
    ): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return ""
        // Leave alphanumeric sender IDs, SIP URIs and shortcodes (*67, 110, 911) untouched.
        if (trimmed.any { it.isLetter() || it == '@' || it == '*' || it == '#' }) return trimmed
        val digits = trimmed.filter { it.isDigit() }
        if (digits.length < 6) return trimmed

        val isIntl = trimmed.startsWith("+")
        val callingCode = if (isIntl) matchCallingCode(digits) else null
        val iso = resolveIso(region, callingCode, fallbackCountry)

        if (systemFormatter != null && iso.isNotEmpty()) {
            val formatted = try {
                systemFormatter(trimmed, iso)?.trim()
            } catch (_: Exception) {
                null
            }
            if (!formatted.isNullOrEmpty() && isWellGrouped(formatted, isIntl)) {
                return formatted
            }
        }

        return if (isIntl) {
            formatInternational(digits, callingCode)
        } else {
            formatLocal(trimmed, digits, iso)
        }
    }

    internal fun resolveIso(region: String?, callingCode: String?, fallbackCountry: String?): String {
        // For international numbers, prefer the country code in the number itself so +886 is
        // never misformatted with a stale region, then fall back to explicit region or device ISO.
        if (callingCode != null) {
            CALLING_CODE_ISO[callingCode]?.let { return it }
        }
        cleanIso(region)?.let { return it }
        cleanIso(fallbackCountry)?.let { return it }
        return if (callingCode != null) "ZZ" else ""
    }

    private fun cleanIso(code: String?): String? =
        code?.trim()?.takeIf { it.length == 2 && it.all { c -> c.isLetter() } }?.uppercase(Locale.ROOT)

    internal fun matchCallingCode(digits: String): String? {
        for (len in 3 downTo 1) {
            if (digits.length > len) {
                val prefix = digits.substring(0, len)
                if (prefix in CALLING_CODE_ISO) return prefix
            }
        }
        return null
    }

    private fun isWellGrouped(formatted: String, isIntl: Boolean): Boolean {
        val body = if (isIntl && formatted.startsWith("+")) {
            val rest = formatted.substring(1).trimStart()
            val sep = rest.indexOfFirst { !it.isDigit() }
            if (sep < 0) return false
            rest.substring(sep + 1).trim()
        } else {
            formatted
        }
        val bodyDigits = body.count { it.isDigit() }
        if (bodyDigits < 7) return true
        // Reject ungrouped blobs like "+1 5550100" where Android stripped separators from 7+ digits.
        return body.any { it == ' ' || it == '-' || it == '(' || it == ')' }
    }

    private fun formatInternational(digits: String, callingCode: String?): String {
        val cc = callingCode ?: return "+${groupGeneric(digits)}"
        val nat = digits.substring(cc.length)
        if (nat.isEmpty()) return "+$cc"
        val formattedNat = when (cc) {
            "1" -> when (nat.length) {
                10 -> "${nat.substring(0, 3)}-${nat.substring(3, 6)}-${nat.substring(6)}"
                7 -> "${nat.substring(0, 3)}-${nat.substring(3)}"
                else -> groupGeneric(nat)
            }
            "886" -> when {
                nat.length == 9 && nat.startsWith("9") ->
                    "${nat.substring(0, 3)} ${nat.substring(3, 6)} ${nat.substring(6)}"
                nat.length == 9 && nat.startsWith("2") ->
                    "2 ${nat.substring(1, 5)} ${nat.substring(5)}"
                nat.length in 8..9 ->
                    "${nat.substring(0, 1)} ${nat.substring(1, nat.length - 4)} ${nat.substring(nat.length - 4)}"
                else -> groupGeneric(nat)
            }
            "81" -> when {
                nat.length == 10 && (nat.startsWith("70") || nat.startsWith("80") || nat.startsWith("90") || nat.startsWith("50")) ->
                    "${nat.substring(0, 2)}-${nat.substring(2, 6)}-${nat.substring(6)}"
                nat.length == 9 && (nat.startsWith("3") || nat.startsWith("6")) ->
                    "${nat.substring(0, 1)}-${nat.substring(1, 5)}-${nat.substring(5)}"
                nat.length == 9 ->
                    "${nat.substring(0, 2)}-${nat.substring(2, 5)}-${nat.substring(5)}"
                else -> groupGeneric(nat)
            }
            "44" -> when {
                nat.length == 10 && nat.startsWith("7") ->
                    "${nat.substring(0, 4)} ${nat.substring(4)}"
                nat.length == 10 && nat.startsWith("2") ->
                    "${nat.substring(0, 2)} ${nat.substring(2, 6)} ${nat.substring(6)}"
                nat.length == 10 ->
                    "${nat.substring(0, 4)} ${nat.substring(4)}"
                else -> groupGeneric(nat)
            }
            "82" -> when {
                nat.length == 10 && nat.startsWith("10") ->
                    "${nat.substring(0, 2)}-${nat.substring(2, 6)}-${nat.substring(6)}"
                nat.length == 9 && nat.startsWith("2") ->
                    "2-${nat.substring(1, 5)}-${nat.substring(5)}"
                else -> groupGeneric(nat)
            }
            "852", "853", "65" -> if (nat.length == 8) "${nat.substring(0, 4)} ${nat.substring(4)}" else groupGeneric(nat)
            "86" -> if (nat.length == 11 && nat.startsWith("1")) {
                "${nat.substring(0, 3)} ${nat.substring(3, 7)} ${nat.substring(7)}"
            } else {
                groupGeneric(nat)
            }
            "966" -> if (nat.length == 9) {
                "${nat.substring(0, 2)} ${nat.substring(2, 5)} ${nat.substring(5)}"
            } else {
                groupGeneric(nat)
            }
            else -> groupGeneric(nat)
        }
        return "+$cc $formattedNat"
    }

    private fun formatLocal(raw: String, digits: String, iso: String): String {
        val byIso = when (iso) {
            "TW" -> when {
                digits.length == 10 && digits.startsWith("09") ->
                    "${digits.substring(0, 4)} ${digits.substring(4, 7)} ${digits.substring(7)}"
                digits.length == 10 && digits.startsWith("0800") ->
                    "0800 ${digits.substring(4, 7)} ${digits.substring(7)}"
                digits.length == 10 && digits.startsWith("02") ->
                    "02 ${digits.substring(2, 6)} ${digits.substring(6)}"
                digits.length in 9..10 && digits.startsWith("0") ->
                    "${digits.substring(0, 2)} ${digits.substring(2, digits.length - 4)} ${digits.substring(digits.length - 4)}"
                else -> null
            }
            "JP" -> when {
                digits.length == 11 && (digits.startsWith("070") || digits.startsWith("080") || digits.startsWith("090") || digits.startsWith("050")) ->
                    "${digits.substring(0, 3)}-${digits.substring(3, 7)}-${digits.substring(7)}"
                digits.length == 10 && (digits.startsWith("03") || digits.startsWith("06")) ->
                    "${digits.substring(0, 2)}-${digits.substring(2, 6)}-${digits.substring(6)}"
                digits.length == 10 && digits.startsWith("0120") ->
                    "0120-${digits.substring(4, 7)}-${digits.substring(7)}"
                else -> null
            }
            "US", "CA" -> when (digits.length) {
                10 -> "(${digits.substring(0, 3)}) ${digits.substring(3, 6)}-${digits.substring(6)}"
                7 -> "${digits.substring(0, 3)}-${digits.substring(3)}"
                else -> null
            }
            "GB" -> when {
                digits.length == 11 && digits.startsWith("07") ->
                    "${digits.substring(0, 5)} ${digits.substring(5)}"
                digits.length == 11 && digits.startsWith("02") ->
                    "${digits.substring(0, 3)} ${digits.substring(3, 7)} ${digits.substring(7)}"
                else -> null
            }
            else -> null
        }
        if (byIso != null) return byIso
        // Preserve already-separated local formats when no region rule matched.
        if (raw.any { it == ' ' || it == '-' || it == '(' || it == ')' }) return raw
        return when {
            digits.length == 10 && digits.startsWith("09") ->
                "${digits.substring(0, 4)} ${digits.substring(4, 7)} ${digits.substring(7)}"
            digits.length == 11 && (digits.startsWith("070") || digits.startsWith("080") || digits.startsWith("090")) ->
                "${digits.substring(0, 3)}-${digits.substring(3, 7)}-${digits.substring(7)}"
            digits.length == 10 ->
                "${digits.substring(0, 3)}-${digits.substring(3, 6)}-${digits.substring(6)}"
            digits.length == 7 ->
                "${digits.substring(0, 3)}-${digits.substring(3)}"
            digits.length == 8 ->
                "${digits.substring(0, 4)}-${digits.substring(4)}"
            else -> groupGeneric(digits)
        }
    }

    private fun groupGeneric(digits: String): String = when (digits.length) {
        in 0..4 -> digits
        5 -> "${digits.substring(0, 2)} ${digits.substring(2)}"
        6 -> "${digits.substring(0, 3)} ${digits.substring(3)}"
        7 -> "${digits.substring(0, 3)}-${digits.substring(3)}"
        8 -> "${digits.substring(0, 4)} ${digits.substring(4)}"
        9 -> "${digits.substring(0, 3)} ${digits.substring(3, 6)} ${digits.substring(6)}"
        10 -> "${digits.substring(0, 3)} ${digits.substring(3, 6)} ${digits.substring(6)}"
        else -> {
            val out = StringBuilder()
            var i = 0
            while (i < digits.length) {
                val left = digits.length - i
                val take = if (left == 4 || left == 2) left else 3
                if (out.isNotEmpty()) out.append(' ')
                out.append(digits, i, (i + take).coerceAtMost(digits.length))
                i += take
            }
            out.toString()
        }
    }
}

/** The words the live screens show for a [LiveState], in the app's UI language. */
object LiveText {
    /** Active UI locale: explicit App language first, then current configuration locale, then [fallbackLang]. */
    fun uiLocale(ctx: Context, fallbackLang: String = "en"): Locale {
        val tag = try {
            com.pixelcallai.streamer.Prefs.appLanguage(ctx)
        } catch (_: Exception) {
            ""
        }
        if (tag.isNotBlank()) {
            val loc = Locale.forLanguageTag(tag)
            if (loc.language.isNotEmpty()) return loc
        }
        return try {
            ctx.resources.configuration.locales.get(0) ?: ownerLocale(fallbackLang)
        } catch (_: Exception) {
            ownerLocale(fallbackLang)
        }
    }

    /** True when the active App UI language is right-to-left (ar, he/iw, fa, ur, ps, sd). */
    fun isUiRtl(ctx: Context): Boolean =
        TextUtils.getLayoutDirectionFromLocale(uiLocale(ctx)) == View.LAYOUT_DIRECTION_RTL

    /** Name, else the number (kept left to right inside a right-to-left line), else "unknown" or "hidden". */
    fun callerTitle(ctx: Context, s: LiveState): String {
        val bidi = BidiFormatter.getInstance(isUiRtl(ctx))
        if (s.callerName.isNotBlank()) return bidi.unicodeWrap(s.callerName)
        val simCountry = try {
            com.pixelcallai.streamer.Prefs.lastSimCountry(ctx).ifBlank { null }
        } catch (_: Exception) {
            null
        }
        val number = formatNumber(s.callerNumber, s.region, simCountry)
        if (number.isNotBlank()) return bidi.unicodeWrap(number, TextDirectionHeuristics.LTR)
        return LiveCallHub.label(ctx, if (s.kind == "hidden") "kind_hidden" else "ring_unknown")
    }

    /** "Mobile · Taiwan": the kind the agent could tell, and the region in the app's UI language. */
    fun callerSubtitle(ctx: Context, s: LiveState): String {
        val parts = mutableListOf<String>()
        val simCountry = try {
            com.pixelcallai.streamer.Prefs.lastSimCountry(ctx).ifBlank { null }
        } catch (_: Exception) {
            null
        }
        if (s.callerName.isNotBlank() && s.callerNumber.isNotBlank()) {
            parts += BidiFormatter.getInstance(isUiRtl(ctx))
                .unicodeWrap(formatNumber(s.callerNumber, s.region, simCountry), TextDirectionHeuristics.LTR)
        }
        kindKey(s.kind)?.let { parts += LiveCallHub.label(ctx, it) }
        regionName(s.region, uiLocale(ctx, s.ownerLang))?.let { parts += it }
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

    fun regionName(region: String?, ownerLang: String): String? =
        regionName(region, ownerLocale(ownerLang))

    fun regionName(region: String?, locale: Locale): String? {
        val r = region?.trim()?.takeIf { it.length == 2 && it.all { c -> c.isLetter() } } ?: return null
        val name = Locale("", r.uppercase(Locale.ROOT)).getDisplayCountry(locale)
        return name.takeIf { it.isNotBlank() && !it.equals(r, ignoreCase = true) }
    }

    fun ownerLocale(lang: String): Locale = Locale.forLanguageTag(lang.ifBlank { "en" })

    /** When the last call was (the phone's time zone, the app's UI date style) and what it was about. */
    fun lastCall(ctx: Context, s: LiveState): String {
        val last = s.last ?: return LiveCallHub.label(ctx, "last_none")
        val at = LiveHubCore.parseIso(last.atIso)?.let {
            try {
                DateTimeFormatter.ofLocalizedDateTime(FormatStyle.SHORT)
                    .withLocale(uiLocale(ctx, s.ownerLang))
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

    fun formatNumber(number: String, region: String?, fallbackCountry: String? = null): String {
        val deviceIso = fallbackCountry?.takeIf { it.isNotBlank() } ?: Locale.getDefault().country
        return PhoneNumberFormat.format(
            raw = number,
            region = region,
            fallbackCountry = deviceIso,
            systemFormatter = { num, iso -> PhoneNumberUtils.formatNumber(num, iso) },
        )
    }
}
