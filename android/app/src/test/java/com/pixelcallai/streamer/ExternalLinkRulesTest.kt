// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExternalLinkRulesTest {
    private val releases = "https://github.com/h4lo-void/bageo-call/releases"

    @Test
    fun release_pages_are_opened() {
        for (u in listOf(
            "$releases/latest",
            "$releases/download/v2.7.0/bageo-phone-standalone-2.7.0.zip",
            "$releases/download/v10.0.12/a_b-c.1.apk",
        )) {
            assertEquals(u, ExternalLinkRules.allowed(u))
        }
        assertEquals("$releases/latest", ExternalLinkRules.allowed("  $releases/latest\n"))
        assertEquals("$releases/latest", ExternalLinkRules.allowed("HTTPS://GitHub.com/h4lo-void/bageo-call/releases/latest"))
    }

    @Test
    fun other_release_addresses_are_dropped() {
        for (u in listOf(
            "$releases",
            "$releases/",
            "$releases/latest/",
            "$releases/latest?x=1",
            "$releases/latest#top",
            "$releases/tag/v2.7.0",
            "$releases/download/v2.7/a.zip",
            "$releases/download/v2.7.0/",
            "$releases/download/v2.7.0/a/b.zip",
            "$releases/download/v2.7.0/..%2Fa.zip",
            "$releases/download/v2.7.0/.",
            "$releases/download/v2.7.0/..",
            "$releases/download/v2.7.0/.hidden",
            "$releases/download/v2.7.0/a b.zip",
            "$releases/download/v2.7.0/a.zip?x=1",
            "https://github.com/h4lo-void/other/releases/latest",
            "https://github.com/h4lo-void/bageo-call/issues",
            "https://github.com.evil.example/h4lo-void/bageo-call/releases/latest",
            "https://evilgithub.com/h4lo-void/bageo-call/releases/latest",
            "https://github.com./h4lo-void/bageo-call/releases/latest",
            "https://github.com:443/h4lo-void/bageo-call/releases/latest",
            "https://github.com:8443/h4lo-void/bageo-call/releases/latest",
            "https://user@github.com/h4lo-void/bageo-call/releases/latest",
            "https://user:pw@github.com/h4lo-void/bageo-call/releases/latest",
            "https://github.com@evil.example/h4lo-void/bageo-call/releases/latest",
            "https://evil.example\\@github.com/h4lo-void/bageo-call/releases/latest",
            "http://github.com/h4lo-void/bageo-call/releases/latest",
        )) {
            assertNull(u, ExternalLinkRules.allowed(u))
        }
    }

    @Test
    fun the_four_web_calendars_are_opened_over_https() {
        for (u in listOf(
            "https://calendar.google.com/calendar/render?action=TEMPLATE&text=Visit&dates=20261114T150000/20261114T160000",
            "https://outlook.live.com/calendar/0/deeplink/compose?path=/calendar/action/compose&rru=addevent&subject=Visit",
            "https://outlook.office.com/calendar/0/deeplink/compose?path=/calendar/action/compose&rru=addevent",
            "https://calendar.yahoo.com/?v=60&title=Visit&st=20261114T150000",
        )) {
            assertEquals(u, ExternalLinkRules.allowed(u))
        }
        assertEquals("https://calendar.yahoo.com/?v=60", ExternalLinkRules.allowed("HTTPS://Calendar.Yahoo.com/?v=60"))
        // A long summary in a non-Latin script: every character is percent-encoded (9 characters each).
        val long = "https://calendar.google.com/calendar/render?action=TEMPLATE&text=Visit&details=" + "%E9%80%9A".repeat(600)
        assertEquals(long, ExternalLinkRules.allowed(long))
    }

    @Test
    fun other_sites_and_local_addresses_are_dropped() {
        for (u in listOf(
            "",
            "   ",
            "https://example.com/",
            "https://www.google.com/calendar",
            "https://google.com/calendar",
            "https://calendar.google.com.evil.example/",
            "https://evil.calendar.google.com/",
            "https://outlook.com/",
            "https://calendar.google.com:444/",
            "https://calendar.google.com:443/",
            "https://u@calendar.google.com/",
            "https://calendar.google.com@evil.example/",
            "https://calendar.google.com./",
            "http://calendar.google.com/",
            "ftp://calendar.google.com/",
            "javascript:alert(1)",
            "intent://calendar.google.com/#Intent;scheme=https;end",
            "file:///sdcard/x",
            "content://x/y",
            "//calendar.google.com/",
            "calendar.google.com",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://0.0.0.0/",
            "https://192.168.1.20:8787/",
            "https://appassets.androidplatform.net/assets/standalone.html",
            "https://calendar.google.com/\nhttps://evil.example/",
            "https://calendar.google.com/x y",
        )) {
            assertNull(u, ExternalLinkRules.allowed(u))
        }
    }
}
