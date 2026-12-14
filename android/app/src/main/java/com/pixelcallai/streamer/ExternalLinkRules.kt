// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.net.URI

/**
 * Which web addresses the page may open in the phone's browser (`openExternal`): Bageo's own
 * GitHub release pages and the four web calendars' "new event" forms, nothing else. Plain
 * logic without Android, so it is tested on a computer; both flavors' `StandaloneUi` call it.
 */
internal object ExternalLinkRules {
    private val CALENDAR_HOSTS = setOf("calendar.google.com", "outlook.live.com", "outlook.office.com", "calendar.yahoo.com")
    private const val RELEASES_HOST = "github.com"
    private val RELEASE_PATH = Regex("/h4lo-void/bageo-call/releases/(latest|download/v\\d{1,6}\\.\\d{1,6}\\.\\d{1,6}/[A-Za-z0-9_-][A-Za-z0-9._-]{0,119})")

    /** The address to open, or null when it is not one the page may open. */
    fun allowed(raw: String): String? {
        val text = raw.trim()
        if (text.isEmpty() || text.length > 16384 || text.any { it.code <= 0x20 || it.code >= 0x7f || it == '\\' }) return null
        val uri = try {
            URI(text)
        } catch (_: Exception) {
            return null
        }
        if (!uri.scheme.equals("https", ignoreCase = true)) return null
        if (uri.rawUserInfo != null || uri.port != -1) return null
        val host = uri.host?.lowercase() ?: return null
        val ok = when (host) {
            RELEASES_HOST -> uri.rawQuery == null && uri.rawFragment == null && RELEASE_PATH.matches(uri.rawPath.orEmpty())
            in CALENDAR_HOSTS -> true
            else -> false
        }
        if (!ok) return null
        val query = uri.rawQuery?.let { "?$it" }.orEmpty()
        val fragment = uri.rawFragment?.let { "#$it" }.orEmpty()
        return "https://$host${uri.rawPath.orEmpty()}$query$fragment"
    }
}
