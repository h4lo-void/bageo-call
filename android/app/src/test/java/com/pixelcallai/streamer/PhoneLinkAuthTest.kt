// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneLinkAuthTest {
    private val key = "00".repeat(32)
    private val cnonce = "11".repeat(32)
    private val snonce = "22".repeat(32)

    @Test
    fun proofs_match_bageo_known_answer() {
        // The same values as phone_link.rs `link_handshake_proofs_match_both_ways`.
        assertEquals(
            "edae13eb159e4215e1f2e7735b5445e0b748df7a1abc3f26f2f713eee7d9bb58",
            PhoneLinkAuth.hostProof(key, cnonce, snonce),
        )
        assertEquals(
            "0cd686cff360ad2b0db8c08f5ebb6d0116f1dfb408c127af87f1d7725ac73b8a",
            PhoneLinkAuth.phoneProof(key, cnonce, snonce),
        )
    }

    @Test
    fun handshake_accepts_only_the_right_host_proof() {
        val ok = PhoneLinkAuth.Session(key, cnonce)
        assertEquals(mapOf("x-bageo-link" to "1", "x-bageo-link-cnonce" to cnonce), ok.headers())
        assertNull("no proof before the host proved itself", ok.helloProof())
        assertTrue(ok.verifyHost(snonce, PhoneLinkAuth.hostProof(key, cnonce, snonce)))
        assertEquals(PhoneLinkAuth.phoneProof(key, cnonce, snonce), ok.helloProof())

        val s = PhoneLinkAuth.Session(key, cnonce)
        assertFalse("missing", s.verifyHost(null, null))
        assertFalse("no proof", s.verifyHost(snonce, ""))
        assertFalse("bad nonce", s.verifyHost("xyz", PhoneLinkAuth.hostProof(key, cnonce, snonce)))
        assertFalse("the phone proof is not the host proof", s.verifyHost(snonce, PhoneLinkAuth.phoneProof(key, cnonce, snonce)))
        assertFalse("another key", s.verifyHost(snonce, PhoneLinkAuth.hostProof("ff".repeat(32), cnonce, snonce)))
        assertNull(s.helloProof())
    }

    @Test
    fun empty_key_never_connects_in_standalone() {
        assertTrue(PhoneLinkAuth.plan(standalone = true, bridgeKey = "", storedKey = null) is PhoneLinkAuth.Plan.Refuse)
        assertTrue(PhoneLinkAuth.plan(standalone = true, bridgeKey = "short", storedKey = key) is PhoneLinkAuth.Plan.Refuse)
        assertTrue(PhoneLinkAuth.plan(standalone = true, bridgeKey = key, storedKey = null) is PhoneLinkAuth.Plan.Check)
        // Bridge flavor: as before until Bageo handed a key, then always the check.
        assertTrue(PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = null) is PhoneLinkAuth.Plan.Legacy)
        assertTrue(PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = key) is PhoneLinkAuth.Plan.Check)
        assertTrue(PhoneLinkAuth.plan(standalone = false, bridgeKey = key, storedKey = null) is PhoneLinkAuth.Plan.Legacy)
    }

    @Test
    fun agent_info_wifi_urls_must_be_pinned_wss_on_the_local_network() {
        val pin = "a1".repeat(32)
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://192.168.1.20:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://10.0.0.5:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://172.20.1.2:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://169.254.3.4:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://bageo.local:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://[fd00::20]:8788/ws?token=k&pin=$pin"))
        assertTrue(PhoneLinkAuth.isAcceptableWifiUrl("wss://[fe80::1]:8788/ws?token=k&pin=$pin"))
        assertFalse("plain", PhoneLinkAuth.isAcceptableWifiUrl("ws://192.168.1.20:8788/ws?token=k"))
        assertFalse("no pin", PhoneLinkAuth.isAcceptableWifiUrl("wss://192.168.1.20:8788/ws?token=k"))
        assertFalse("public address", PhoneLinkAuth.isAcceptableWifiUrl("wss://203.0.113.9:8788/ws?token=k&pin=$pin"))
        assertFalse("a name", PhoneLinkAuth.isAcceptableWifiUrl("wss://evil.example:8788/ws?token=k&pin=$pin"))
        assertFalse("not quite private", PhoneLinkAuth.isAcceptableWifiUrl("wss://172.32.0.1:8788/ws?token=k&pin=$pin"))
        assertFalse("loopback", PhoneLinkAuth.isAcceptableWifiUrl("wss://127.0.0.1:8788/ws?token=k&pin=$pin"))
        assertFalse("global IPv6", PhoneLinkAuth.isAcceptableWifiUrl("wss://[2001:db8::1]:8788/ws?token=k&pin=$pin"))

        assertTrue(PhoneLinkAuth.isAcceptableConsoleUrl("http://192.168.1.20:8787/calls/"))
        assertTrue(PhoneLinkAuth.isAcceptableConsoleUrl("https://bageo.local/calls/"))
        assertFalse(PhoneLinkAuth.isAcceptableConsoleUrl("https://app.example/calls/"))
        assertFalse(PhoneLinkAuth.isAcceptableConsoleUrl("javascript:alert(1)"))
    }

    @Test
    fun stored_list_keeps_only_pinned_wss() {
        val pin = "a1".repeat(32)
        val pinned = "wss://192.168.1.20:8788/ws?token=k&pin=$pin"
        val plain = "ws://192.168.1.20:8788/ws?token=k"
        assertEquals(listOf(pinned), PhoneLinkAuth.pinnedOnly(listOf(pinned, plain)))
        assertEquals(emptyList<String>(), PhoneLinkAuth.pinnedOnly(listOf(plain)))
        assertTrue(PhoneLinkAuth.isPinned(pinned))
        assertFalse("an old plain IP pairing is dropped", PhoneLinkAuth.isPinned(plain))
    }

    @Test
    fun unchecked_loopback_is_refused_once_a_pinned_pairing_exists() {
        val pin = "a1".repeat(32)
        val usb = "ws://127.0.0.1:8765"
        val pinned = "wss://192.168.1.20:8788/ws?token=k&pin=$pin"
        assertTrue("no network pairing: as before", PhoneLinkAuth.uncheckedAllowed(usb, listOf(usb)))
        assertFalse(PhoneLinkAuth.uncheckedAllowed(usb, listOf(usb, pinned)))
        assertTrue("the pinned address itself", PhoneLinkAuth.uncheckedAllowed(pinned, listOf(usb, pinned)))
    }

    @Test
    fun the_call_connection_never_goes_unchecked_to_usb_once_a_pinned_pairing_exists() {
        val pin = "a1".repeat(32)
        val usb = "ws://127.0.0.1:8765"
        val pinned = "wss://192.168.1.20:8788/ws?token=k&pin=$pin"
        // No key: the pinned address instead of USB, and USB itself is refused.
        assertEquals(pinned, PhoneLinkAuth.mediaUrl(usb, listOf(usb, pinned), hasKey = false))
        assertTrue(PhoneLinkAuth.mediaPlan(PhoneLinkAuth.Plan.Legacy, usb, listOf(usb, pinned)) === PhoneLinkAuth.Plan.Refuse)
        assertTrue(PhoneLinkAuth.mediaPlan(PhoneLinkAuth.Plan.Legacy, pinned, listOf(usb, pinned)) === PhoneLinkAuth.Plan.Legacy)
        // No network pairing and no key: still no unchecked call connection to USB.
        assertEquals(usb, PhoneLinkAuth.mediaUrl(usb, listOf(usb), hasKey = false))
        assertTrue(PhoneLinkAuth.mediaPlan(PhoneLinkAuth.Plan.Legacy, usb, listOf(usb)) === PhoneLinkAuth.Plan.Refuse)
        // With a key: USB stays, and the check runs on it.
        assertEquals(usb, PhoneLinkAuth.mediaUrl(usb, listOf(usb, pinned), hasKey = true))
        val check = PhoneLinkAuth.Plan.Check(PhoneLinkAuth.Session(key))
        assertTrue(PhoneLinkAuth.mediaPlan(check, usb, listOf(usb, pinned)) === check)
    }

    @Test
    fun ip_pairing_link_key_is_given_out_once_for_its_address() {
        val url = "wss://192.168.1.20:8787/ws?token=k&pin=${"a1".repeat(32)}"
        IpPairing.rememberLinkKey(url, key.uppercase())
        assertNull("another address", IpPairing.takeLinkKey("wss://192.168.1.30:8787/ws"))
        assertEquals(key, IpPairing.takeLinkKey(url))
        assertNull("once", IpPairing.takeLinkKey(url))
        IpPairing.rememberLinkKey(url, null)
        assertEquals("an older Bageo sent none: the old key goes", "", IpPairing.takeLinkKey(url))
        IpPairing.rememberLinkKey(url, "not-a-key")
        assertEquals("", IpPairing.takeLinkKey(url))
    }

    @Test
    fun verified_means_checked_or_pinned() {
        val pin = "a1".repeat(32)
        assertTrue(PhoneLinkAuth.verified(true, "ws://127.0.0.1:8765"))
        assertFalse(PhoneLinkAuth.verified(false, "ws://127.0.0.1:8765"))
        assertTrue(PhoneLinkAuth.verified(false, "wss://192.168.1.20:8788/ws?token=k&pin=$pin"))
    }

    @Test
    fun only_a_checked_or_wss_connection_is_trusted() {
        val pin = "a1".repeat(32)
        val usb = "ws://127.0.0.1:8765"
        assertTrue(PhoneLinkAuth.trusted(true, usb))
        // No link key yet: whoever listens on the USB address gets only who the phone is.
        assertFalse(PhoneLinkAuth.trusted(false, usb))
        // Plain addresses are never trusted unchecked, however they are written.
        for (plain in listOf(
            "ws://192.168.1.20:8787/ws?token=k",
            "ws://[fd00::20]:8787/ws?token=k",
            "ws://bageo.local:8787/ws",
            "ws://2130706433:8765",
            "ws://0x7f000001:8765",
            "ws://0177.0.0.1:8765",
            "ws://[::ffff:7f00:1]:8765",
            "ws://[0::1]:8765",
        )) {
            assertFalse(plain, PhoneLinkAuth.trusted(false, plain))
        }
        assertTrue("pinned", PhoneLinkAuth.trusted(false, "wss://192.168.1.20:8788/ws?token=k&pin=$pin"))
        assertTrue("checked by the system's CAs", PhoneLinkAuth.trusted(false, "wss://bageo.example.org/ws?token=k"))
    }

    @Test
    fun without_a_key_a_plain_address_typed_by_hand_is_not_used() {
        val usb = "ws://127.0.0.1:8765"
        val legacy = PhoneLinkAuth.plan(false, null, null)
        assertTrue(legacy === PhoneLinkAuth.Plan.Legacy)
        // The USB default address: only so Bageo hands the key over USB.
        assertTrue(PhoneLinkAuth.connectPlan(legacy, usb, usb) === PhoneLinkAuth.Plan.Legacy)
        for (plain in listOf("ws://192.168.1.20:8787/ws?token=k", "ws://127.0.0.1:9000", "ws://localhost:8765")) {
            assertTrue(plain, PhoneLinkAuth.connectPlan(legacy, plain, usb) === PhoneLinkAuth.Plan.Refuse)
        }
        assertTrue(PhoneLinkAuth.connectPlan(legacy, "wss://bageo.example.org/ws", usb) === PhoneLinkAuth.Plan.Legacy)
        // With the key the check runs anywhere; standalone without its key waits as before.
        val check = PhoneLinkAuth.Plan.Check(PhoneLinkAuth.Session(key))
        assertTrue(PhoneLinkAuth.connectPlan(check, "ws://192.168.1.20:8787/ws", usb) === check)
        assertTrue(PhoneLinkAuth.connectPlan(PhoneLinkAuth.Plan.Refuse, usb, usb) === PhoneLinkAuth.Plan.Refuse)
        // The call connection: never plain and unchecked; a wss:// address typed by hand still works.
        val ca = "wss://bageo.example.org/ws?token=k"
        assertEquals(ca, PhoneLinkAuth.mediaUrl(ca, listOf(ca), hasKey = false))
        assertTrue(PhoneLinkAuth.mediaPlan(legacy, ca, listOf(ca)) === PhoneLinkAuth.Plan.Legacy)
        assertTrue(PhoneLinkAuth.mediaPlan(legacy, "ws://192.168.1.20:8787/ws", listOf("ws://192.168.1.20:8787/ws")) === PhoneLinkAuth.Plan.Refuse)
    }

    @Test
    fun an_unchecked_call_connection_does_not_dial() {
        for (type in listOf("place_call", "add_call")) {
            assertFalse(type, PhoneLinkAuth.mediaMessageAllowed(type, false))
            assertTrue(type, PhoneLinkAuth.mediaMessageAllowed(type, true))
        }
        for (type in listOf("tts_start", "tts_end", "hangup", "dtmf", "add_call_abort", "ready", "")) {
            assertTrue(type, PhoneLinkAuth.mediaMessageAllowed(type, false))
        }
    }

    /** "Test connection" counts only an address the app would use ([PhoneLinkAuth.connectPlan]). */
    @Test
    fun the_connection_test_follows_the_connect_plan() {
        val usb = "ws://127.0.0.1:8765"
        val noKey = PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = null)
        assertTrue(noKey === PhoneLinkAuth.Plan.Legacy)
        val typed = "ws://192.168.1.20:8787/ws?token=secret"
        assertTrue("plain, typed, no key", PhoneLinkAuth.connectPlan(noKey, typed, usb) === PhoneLinkAuth.Plan.Refuse)
        assertTrue("the USB address", PhoneLinkAuth.connectPlan(noKey, usb, usb) === PhoneLinkAuth.Plan.Legacy)
        assertTrue("wss://", PhoneLinkAuth.connectPlan(noKey, "WSS://192.168.1.20:8788/ws", usb) === PhoneLinkAuth.Plan.Legacy)
        val withKey = PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = key)
        assertTrue("with the key it is checked", PhoneLinkAuth.connectPlan(withKey, typed, usb) === withKey)
        assertTrue(PhoneLinkAuth.isWss(" wss://x/ws"))
        assertFalse(PhoneLinkAuth.isWss("ws://x/ws"))
    }

    @Test
    fun the_connection_test_sends_link_headers_and_pins_tls() {
        val usb = "ws://127.0.0.1:8765"
        val withKey = PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = key)
        val checked = PhoneLinkAuth.connectPlan(withKey, "wss://192.168.1.20:8788/ws", usb)
        val headers = connectionTestHeaders(checked)
        assertTrue(headers != null)
        assertEquals("1", headers!![PhoneLinkAuth.HEADER_LINK])
        assertEquals(64, headers[PhoneLinkAuth.HEADER_CNONCE]?.length)
        val noKey = PhoneLinkAuth.plan(standalone = false, bridgeKey = null, storedKey = null)
        assertTrue(connectionTestHeaders(PhoneLinkAuth.connectPlan(noKey, usb, usb)) == null)
        val pin = "ab".repeat(32)
        assertTrue(connectionTestPinsTls("wss://192.168.1.20:8788/ws?pin=$pin"))
        assertFalse(connectionTestPinsTls("wss://192.168.1.20:8788/ws"))
        assertFalse(connectionTestPinsTls("ws://127.0.0.1:8765"))
        val plainTyped = "ws://192.168.1.20:8787/ws?token=k"
        assertEquals(
            R.string.test_fail_plain_no_key,
            connectionTestRefusal(noKey, PhoneLinkAuth.connectPlan(noKey, plainTyped, usb)),
        )
        val standaloneNoKey = PhoneLinkAuth.plan(standalone = true, bridgeKey = "", storedKey = null)
        assertEquals(
            R.string.test_fail_auth,
            connectionTestRefusal(standaloneNoKey, PhoneLinkAuth.connectPlan(standaloneNoKey, usb, usb)),
        )
        assertNull(connectionTestRefusal(noKey, PhoneLinkAuth.connectPlan(noKey, usb, usb)))
        assertNull(connectionTestRefusal(withKey, checked))
    }
}
