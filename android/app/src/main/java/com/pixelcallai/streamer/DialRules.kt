// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

/**
 * Numbers the app refuses to call or text for Bageo (`place_call`, `add_call`,
 * `send_sms`), whatever Bageo asks: emergency and other short codes, MMI codes, numbers
 * written after an international call prefix, numbers of a calling code Bageo does not
 * know, and premium-rate numbers; a call Bageo places ([checkDial]) also a number of
 * another country than the SIM's unless Bageo says it may call abroad. The same rules
 * as Bageo's own check (`errands.rs`: `clean_number`, `short_code`,
 * `international_prefix`, `PREMIUM`; `phone_region.rs`: the calling codes), which also
 * checks the number plan in full; this copy is the phone's last line. Plain Kotlin, so
 * the rules are easy to test.
 */
object DialRules {
    const val BAD_NUMBER = "bad_number"
    const val NOT_ALLOWED = "not_allowed"

    /** Premium-rate national prefixes (after the trunk 0), by country. */
    private val PREMIUM = mapOf(
        "tw" to listOf("20"),
        "jp" to listOf("990"),
        "kr" to listOf("60"),
        "hk" to listOf("900"),
        "sg" to listOf("1900"),
        "gb" to listOf("9"),
        "de" to listOf("900", "137", "138"),
        "fr" to listOf("89"),
        "au" to listOf("190"),
    )
    private val NANP_PREMIUM = listOf("900", "976")

    /**
     * Every calling code Bageo knows (`phone_region.rs`) and its countries, the main one
     * first. Calling codes are prefix-free: a `+` number starts with at most one.
     */
    private val COUNTRIES: List<Pair<String, List<String>>> = listOf(
        "1 us ca ag ai as bb bm bs dm do gd gu jm kn ky lc mp ms pr sx tc tt vc vg vi", "7 ru kz",
        "20 eg", "211 ss", "212 ma eh", "213 dz", "216 tn", "218 ly", "220 gm", "221 sn", "222 mr",
        "223 ml", "224 gn", "225 ci", "226 bf", "227 ne", "228 tg", "229 bj", "230 mu", "231 lr",
        "232 sl", "233 gh", "234 ng", "235 td", "236 cf", "237 cm", "238 cv", "239 st", "240 gq",
        "241 ga", "242 cg", "243 cd", "244 ao", "245 gw", "246 io", "247 ac", "248 sc", "249 sd",
        "250 rw", "251 et", "252 so", "253 dj", "254 ke", "255 tz", "256 ug", "257 bi", "258 mz",
        "260 zm", "261 mg", "262 re yt", "263 zw", "264 na", "265 mw", "266 ls", "267 bw", "268 sz",
        "269 km", "27 za", "290 sh ta", "291 er", "297 aw", "298 fo", "299 gl",
        "30 gr", "31 nl", "32 be", "33 fr", "34 es", "350 gi", "351 pt", "352 lu", "353 ie", "354 is",
        "355 al", "356 mt", "357 cy", "358 fi ax", "359 bg", "36 hu", "370 lt", "371 lv", "372 ee",
        "373 md", "374 am", "375 by", "376 ad", "377 mc", "378 sm", "380 ua", "381 rs", "382 me",
        "383 xk", "385 hr", "386 si", "387 ba", "389 mk", "39 it va", "40 ro", "41 ch", "420 cz",
        "421 sk", "423 li", "43 at", "44 gb gg im je", "45 dk", "46 se", "47 no sj", "48 pl", "49 de",
        "500 fk", "501 bz", "502 gt", "503 sv", "504 hn", "505 ni", "506 cr", "507 pa", "508 pm",
        "509 ht", "51 pe", "52 mx", "53 cu", "54 ar", "55 br", "56 cl", "57 co", "58 ve", "590 gp bl mf",
        "591 bo", "592 gy", "593 ec", "594 gf", "595 py", "596 mq", "597 sr", "598 uy", "599 cw bq",
        "60 my", "61 au cx cc", "62 id", "63 ph", "64 nz", "65 sg", "66 th", "670 tl", "672 nf",
        "673 bn", "674 nr", "675 pg", "676 to", "677 sb", "678 vu", "679 fj", "680 pw", "681 wf",
        "682 ck", "683 nu", "685 ws", "686 ki", "687 nc", "688 tv", "689 pf", "690 tk", "691 fm",
        "692 mh", "81 jp", "82 kr", "84 vn", "850 kp", "852 hk", "853 mo", "855 kh", "856 la", "86 cn",
        "880 bd", "886 tw", "90 tr", "91 in", "92 pk", "93 af", "94 lk", "95 mm", "960 mv", "961 lb",
        "962 jo", "963 sy", "964 iq", "965 kw", "966 sa", "967 ye", "968 om", "970 ps", "971 ae",
        "972 il", "973 bh", "974 qa", "975 bt", "976 mn", "977 np", "98 ir", "992 tj", "993 tm",
        "994 az", "995 ge", "996 kg", "998 uz",
    ).map { line -> line.split(' ').let { it[0] to it.drop(1) } }
    private val NANP = COUNTRIES.first { it.first == "1" }.second.toSet()

    /** The number without what people write around the digits; null when it is not one. */
    fun clean(raw: String): String? {
        val out = StringBuilder()
        for (c0 in raw.trim()) {
            val c = when (c0) {
                in '０'..'９' -> '0' + (c0 - '０')
                '＋' -> '+'
                else -> c0
            }
            when {
                c in '0'..'9' -> out.append(c)
                c == '+' && out.isEmpty() -> out.append('+')
                c == ' ' || c == '-' || c == '(' || c == ')' || c == '.' || c == '\u3000' || c == '－' || c == '（' || c == '）' -> {}
                else -> return null
            }
        }
        val digits = out.trimStart('+').length
        return if (digits in 1..15) out.toString() else null
    }

    /** The calling code of a country (ISO 3166 alpha-2, lowercase); null when unknown. */
    private fun codeOf(country: String): String? = COUNTRIES.firstOrNull { country in it.second }?.first

    /** The calling code `digits` (of a `+` number) start with, and its main country. */
    private fun split(digits: String): Pair<String, String>? =
        (1..3).filter { digits.length > it }.firstNotNullOfOrNull { n ->
            COUNTRIES.firstOrNull { it.first == digits.take(n) }?.let { it.first to it.second.first() }
        }

    private fun internationalPrefix(region: String, digits: String): Boolean =
        digits.startsWith("00") ||
            (region == "tw" && digits.startsWith("01")) ||
            (region in NANP && digits.startsWith("011")) ||
            (region == "jp" && digits.startsWith("010")) ||
            ((region == "ru" || region == "kz") && digits.startsWith("810"))

    private fun premium(region: String, national: String): Boolean {
        val list = if (region in NANP) NANP_PREMIUM else PREMIUM[region].orEmpty()
        return list.any { national.startsWith(it) } || (region == "tw" && national.startsWith("1"))
    }

    /**
     * Null when [number] may be called or texted from a SIM of [simCountry] (ISO 3166
     * alpha-2, "" when unknown); else [BAD_NUMBER] or [NOT_ALLOWED]. A `+` number of
     * another country may be (a text abroad, the owner's own number abroad).
     */
    fun check(number: String, simCountry: String): String? = rules(number, simCountry, abroadOk = true)

    /**
     * [check] for a call Bageo asks the phone to place (`place_call`): a `+` number of a
     * calling code other than the SIM's ([simCountry]; every one when it is unknown) only
     * with [abroadOk] — Bageo had that call abroad confirmed (an errand), or the owner
     * listed that very number with its country code (a call-back).
     */
    fun checkDial(number: String, simCountry: String, abroadOk: Boolean): String? =
        rules(number, simCountry, abroadOk)

    private fun rules(number: String, simCountry: String, abroadOk: Boolean): String? {
        if (number.contains('*') || number.contains('#')) return BAD_NUMBER
        val n = clean(number) ?: return BAD_NUMBER
        val digits = n.trimStart('+')
        if (digits.length <= 7) return NOT_ALLOWED
        val region = simCountry.trim().lowercase()
        if (n.startsWith('+')) {
            val (code, country) = split(digits) ?: return NOT_ALLOWED
            if (!abroadOk && code != codeOf(region)) return NOT_ALLOWED
            val national = digits.removePrefix(code).trimStart('0')
            return if (premium(country, national)) NOT_ALLOWED else null
        }
        if (internationalPrefix(region, digits)) return NOT_ALLOWED
        if (region.isEmpty()) return null
        val national = if (region in NANP && digits.length == 11 && digits.startsWith('1')) digits.drop(1) else digits.trimStart('0')
        return if (premium(region, national)) NOT_ALLOWED else null
    }
}
