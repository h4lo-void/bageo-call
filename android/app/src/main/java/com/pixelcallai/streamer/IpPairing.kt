// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import com.pixelcallai.streamer.pairv2.Spake2
import java.net.URL
import java.net.URLEncoder
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLSocketFactory
import org.json.JSONObject

/**
 * Pairing by IP address, for a Bageo the phone cannot be plugged into (in Docker or on
 * another computer). The owner types Bageo's address and the 6-digit code the web
 * console made; [claim] proves the code with SPAKE2 ([Spake2]) and gets the pairing key
 * (and the link key, see [takeLinkKey]); the phone then connects to
 * `wss://<the address typed><path>?token=<key>&pin=<sha256>` (see [Prefs.setIpUrl]).
 *
 * The parsing rules are plain Kotlin (no Android classes) so they are easy to test;
 * [claim] does network work and must not run on the main thread.
 */
object IpPairing {
    /** Bageo's port when none is typed. */
    const val DEFAULT_PORT = 8787
    const val START_PATH = "/api/phone-pairing/v2/start"
    const val FINISH_PATH = "/api/phone-pairing/v2/finish"
    private const val CODE_DIGITS = 6
    private val SCHEME = Regex("^[A-Za-z][A-Za-z0-9+.-]*://")
    private val NAME = Regex("^[A-Za-z0-9.-]+$")
    private val IPV6 = Regex("^[0-9A-Fa-f:.]+$")

    data class Address(val host: String, val port: Int) {
        /** The host as written in a URL: an IPv6 address goes in brackets. */
        val urlHost: String get() = if (host.contains(':')) "[$host]" else host
    }

    /** Why pairing failed, for the message shown. */
    enum class Failure { UNREACHABLE, BAD_CODE, TOO_MANY, WIFI_OFF, OLD_HOST }

    sealed class Outcome {
        data class Paired(val wsUrl: String) : Outcome()
        data class Failed(val failure: Failure) : Outcome()
    }

    /**
     * `192.168.1.20`, `192.168.1.20:9000`, `http://192.168.1.20:8787/`, a host name or
     * `[IPv6]:port`. Blanks around it, a scheme and a path are dropped; no port means
     * [DEFAULT_PORT]. Null when it is not an address.
     */
    fun parseAddress(raw: String): Address? {
        val s = raw.trim().replaceFirst(SCHEME, "")
            .substringBefore('/').substringBefore('?').substringBefore('#').trim()
        if (s.isEmpty()) return null
        val host: String
        val portText: String?
        when {
            s.startsWith("[") -> {
                val end = s.indexOf(']')
                if (end < 2) return null
                host = s.substring(1, end)
                val rest = s.substring(end + 1)
                portText = when {
                    rest.isEmpty() -> null
                    rest.startsWith(":") -> rest.substring(1)
                    else -> return null
                }
                if (!IPV6.matches(host)) return null
            }
            s.count { it == ':' } > 1 -> {
                host = s
                portText = null
                if (!IPV6.matches(host)) return null
            }
            else -> {
                host = s.substringBefore(':')
                portText = if (s.contains(':')) s.substringAfter(':') else null
                if (!NAME.matches(host)) return null
            }
        }
        val port = if (portText == null) {
            DEFAULT_PORT
        } else {
            portText.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
        }
        return Address(host, port)
    }

    /** The code without blanks or dashes; null unless it is 6 digits. */
    fun normalizeCode(raw: String): String? =
        raw.filterNot { it.isWhitespace() || it == '-' }.takeIf { it.length == CODE_DIGITS && it.all { c -> c in '0'..'9' } }

    fun startUrl(address: Address): String = "https://${address.urlHost}:${address.port}$START_PATH"

    fun finishUrl(address: Address): String = "https://${address.urlHost}:${address.port}$FINISH_PATH"

    /**
     * Where the phone connects: the address typed, the path Bageo gave (`/ws` when it gave
     * none or an odd one), the pairing key, and — when paired over HTTPS — the server's
     * SHA-256 certificate pin (`wss://…&pin=<sha256>`).
     */
    fun wsUrl(address: Address, path: String?, token: String, tlsPin: String? = null): String {
        val p = path?.trim()?.takeIf { it.startsWith("/") && !it.contains('?') && !it.contains('#') } ?: "/ws"
        val encToken = URLEncoder.encode(token.trim(), "UTF-8")
        val cleanPin = tlsPin?.trim()?.lowercase()?.takeIf { TlsPinning.isValidPin(it) }
        return if (cleanPin != null) {
            "wss://${address.urlHost}:${address.port}$p?token=$encToken&pin=$cleanPin"
        } else {
            "ws://${address.urlHost}:${address.port}$p?token=$encToken"
        }
    }

    /** The link key of the last pairing, until [Prefs.setIpUrl] stores the address it came with. */
    private val pairedLinkKey = AtomicReference<Pair<String, String>?>(null)

    /**
     * Keep the link key Bageo sent with a pairing ([PhoneLinkAuth]); "" when it sent none
     * (an older Bageo): the new pairing then clears a key from another Bageo.
     */
    fun rememberLinkKey(wsUrl: String, rawKey: String?) {
        pairedLinkKey.set(wsUrl to (PhoneLinkAuth.normalizeKey(rawKey) ?: ""))
    }

    /**
     * The link key that came with pairing [wsUrl]: a key, "" for none, or null when [wsUrl]
     * was not just paired. Given out once.
     */
    fun takeLinkKey(wsUrl: String): String? {
        val pending = pairedLinkKey.get() ?: return null
        if (pending.first != wsUrl.trim()) return null
        return if (pairedLinkKey.compareAndSet(pending, null)) pending.second else null
    }

    /**
     * What an error answer means: Bageo's `code`, else the HTTP status. No such page
     * (404), or a page instead of JSON (403: an older Bageo's sign-in page), is a Bageo
     * too old for this way of pairing.
     */
    fun failureFor(status: Int, code: String?, answeredJson: Boolean = true): Failure = when {
        code == "too_many_tries" || status == 429 -> Failure.TOO_MANY
        code == "phone_wifi_off" -> Failure.WIFI_OFF
        code == "wrong_code" || code == "no_code" || code == "no_session" || code == "bad_request" -> Failure.BAD_CODE
        status == 404 || (status == 403 && !answeredJson) -> Failure.OLD_HOST
        status == 403 -> Failure.BAD_CODE
        else -> Failure.UNREACHABLE
    }

    /** One answer: the HTTP status and the JSON body (null when it is not JSON). */
    private class Answer(val status: Int, val json: JSONObject?)

    /**
     * POST to [url] over TLS with [factory]. [body] runs once the TLS handshake is done
     * (so the certificate is known) and gives the JSON to send; null stops.
     */
    private fun post(url: String, factory: SSLSocketFactory, body: () -> JSONObject?): Answer? {
        val conn = URL(url).openConnection() as HttpsURLConnection
        try {
            conn.sslSocketFactory = factory
            // A LAN address has no name a CA vouches for: the certificate is what counts.
            conn.hostnameVerifier = HostnameVerifier { _, _ -> true }
            conn.requestMethod = "POST"
            conn.connectTimeout = 6_000
            conn.readTimeout = 10_000
            conn.instanceFollowRedirects = false
            conn.useCaches = false
            conn.doOutput = true
            conn.setRequestProperty("Content-Type", "application/json")
            conn.setRequestProperty("Accept", "application/json")
            conn.connect()
            val bytes = body()?.toString()?.toByteArray(Charsets.UTF_8) ?: return null
            conn.outputStream.use { it.write(bytes) }
            val status = conn.responseCode
            val stream = if (status in 200..299) conn.inputStream else conn.errorStream
            val text = stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }.orEmpty()
            val json = try {
                JSONObject(text)
            } catch (_: Exception) {
                null
            }
            return Answer(status, json)
        } finally {
            conn.disconnect()
        }
    }

    /**
     * Prove [code] to Bageo at [address] with SPAKE2 ([Spake2]) over TLS and get the
     * pairing key. The start goes to whatever certificate answers; its SHA-256 is in the
     * exchange (B's identity), so someone in between with another certificate learns
     * nothing it could test codes with, and Bageo refuses the phone's confirmation. The
     * finish goes only to that same certificate, and nothing is kept unless Bageo's
     * confirmation (cB) is right. The phone then pins that certificate for `wss://`.
     * Never the older way of pairing. Blocks: not on the main thread.
     */
    fun claim(address: Address, code: String): Outcome = try {
        val observedPin = AtomicReference<String?>(null)
        val firstContact = TlsPinning.pairingHandshakeContext(observedPin).socketFactory
        var phone: Spake2.Phone? = null
        var pin: String? = null
        val started = post(startUrl(address), firstContact) {
            val seen = observedPin.get()?.takeIf { TlsPinning.isValidPin(it) } ?: return@post null
            pin = seen
            val side = Spake2.start(code, seen)
            phone = side
            JSONObject().put("pA", Spake2.hex(side.share))
        }
        val side = phone
        val seenPin = pin
        val json = started?.json
        when {
            started == null || side == null || seenPin == null -> Outcome.Failed(Failure.UNREACHABLE)
            started.status != 200 || json == null || !json.optBoolean("ok") ->
                Outcome.Failed(failureFor(started.status, json?.optString("code"), json != null))
            else -> finishClaim(address, side, seenPin, json)
        }
    } catch (_: Exception) {
        Outcome.Failed(Failure.UNREACHABLE)
    }

    private fun finishClaim(address: Address, side: Spake2.Phone, pin: String, started: JSONObject): Outcome {
        val session = started.optString("session")
        val exchange = side.finish(Spake2.hexDecode(started.optString("pB")))
        if (session.isBlank() || exchange == null) return Outcome.Failed(Failure.UNREACHABLE)
        // Only the certificate the start saw: the one in the exchange.
        val finished = post(finishUrl(address), TlsPinning.pinnedSocketFactory(pin)) {
            JSONObject().put("session", session).put("cA", Spake2.hex(exchange.phoneConfirm()))
        } ?: return Outcome.Failed(Failure.UNREACHABLE)
        val json = finished.json
        if (finished.status != 200 || json == null || !json.optBoolean("ok")) {
            return Outcome.Failed(failureFor(finished.status, json?.optString("code"), json != null))
        }
        val token = json.optString("token")
        // Bageo proves it knew the code too; nothing is kept before that.
        if (!exchange.checkHost(Spake2.hexDecode(json.optString("cB"))) || token.isBlank()) {
            return Outcome.Failed(Failure.BAD_CODE)
        }
        val url = wsUrl(address, json.optString("path"), token, pin)
        // The link key came in the same pinned answer; [Prefs.setIpUrl] keeps it.
        rememberLinkKey(url, json.optString("link_key"))
        return Outcome.Paired(url)
    }
}
