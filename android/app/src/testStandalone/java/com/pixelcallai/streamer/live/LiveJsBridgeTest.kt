// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveJsBridgeTest {
    @Test
    fun write_null_state_returns_empty_string() {
        assertEquals("", LiveStateJson.write(null))
    }

    @Test
    fun write_live_state_uses_canonical_wire_shape_and_preserves_multilingual_notes() {
        val state = LiveState(
            call = "lc_1735000000123",
            recordId = "rec_demo_1",
            instanceId = 7L,
            phase = LivePhase.AI_ANSWERING,
            mode = "incoming",
            callerNumber = "+966-55-000-0000",
            callerName = "Test Caller",
            region = "sa",
            kind = "mobile",
            last = LastCall("2026-12-10T08:15:00+08:00", "สวัสดีมีพัสดุมาส่งครับ", "normal"),
            lines = listOf(
                LiveLine("l1", Who.CALLER, "مرحبا، لدي طرد لك", true, "ar", "你好，我有包裹給你", null),
                LiveLine("l2", Who.AI, "お荷物のお届けです", true, "ja", null, null),
                LiveLine("n1", Who.OWNER, "我今天在家 👨‍👩‍👧 e\u0301", true, null, null, "nid1"),
            ),
            verdict = LiveVerdict("scenario", "delivery", "看起來是送貨通知", null, "high", false, false),
            aiSpeaking = true,
            startedAtMs = 1735000003000L,
            ringEndsAtMs = 1735000006000L,
            ownerLang = "zh-TW",
            rtl = false,
            labels = mapOf("who_owner_note" to "你告訴 AI"),
            translateActive = true,
            translateDismissed = false,
            notes = listOf(
                NoteState("nid1", NoteStatus.SENT, null),
                NoteState("nid2", NoteStatus.DROPPED, "rate"),
            ),
            noteNotice = "note_dropped_other",
        )

        val encoded = LiveStateJson.write(state)
        val parsed = LiveJson.parse(encoded) as? LiveJson.Obj
        assertNotNull(parsed)
        assertEquals("1", (parsed!!.map["v"] as LiveJson.Num).raw)
        assertEquals("lc_1735000000123", (parsed.map["call"] as LiveJson.Str).value)
        assertEquals("ai_answering", (parsed.map["phase"] as LiveJson.Str).value)
        assertEquals("zh-TW", (parsed.map["lang"] as LiveJson.Str).value)
        assertEquals("ltr", (parsed.map["dir"] as LiveJson.Str).value)
        assertEquals("true", ((parsed.map["ai_speaking"] as LiveJson.Bool).value).toString())

        val caller = (parsed.map["caller"] as LiveJson.Obj).map
        assertEquals("+966-55-000-0000", (caller["number"] as LiveJson.Str).value)
        assertEquals("Test Caller", (caller["name"] as LiveJson.Str).value)
        assertEquals("sa", (caller["region"] as LiveJson.Str).value)
        assertEquals("mobile", (caller["kind"] as LiveJson.Str).value)

        val verdict = (parsed.map["verdict"] as LiveJson.Obj).map
        assertEquals("", (verdict["advice"] as LiveJson.Str).value)

        val lines = (parsed.map["lines"] as LiveJson.Arr).items
        assertEquals(3, lines.size)
        val l0 = (lines[0] as LiveJson.Obj).map
        assertEquals("caller", (l0["who"] as LiveJson.Str).value)
        assertEquals("مرحبا، لدي طرد لك", (l0["text"] as LiveJson.Str).value)
        assertEquals("你好，我有包裹給你", (l0["tr"] as LiveJson.Str).value)

        val l2 = (lines[2] as LiveJson.Obj).map
        assertEquals("owner", (l2["who"] as LiveJson.Str).value)
        assertEquals("nid1", (l2["nid"] as LiveJson.Str).value)
        assertTrue((l2["text"] as LiveJson.Str).value.contains("👨‍👩‍👧"))

        val notes = (parsed.map["notes"] as LiveJson.Arr).items
        assertEquals("sent", ((notes[0] as LiveJson.Obj).map["status"] as LiveJson.Str).value)
        assertEquals("dropped", ((notes[1] as LiveJson.Obj).map["status"] as LiveJson.Str).value)
        assertEquals("rate", ((notes[1] as LiveJson.Obj).map["why"] as LiveJson.Str).value)
        assertEquals("note_dropped_other", (parsed.map["note_notice"] as LiveJson.Str).value)
    }

    @Test
    fun parse_action_covers_all_eight_bridge_actions_and_sanitizes_note() {
        assertEquals(LiveAction.Reject, LiveBridgeCodec.parseAction("reject", "{}"))
        assertEquals(LiveAction.AiNow, LiveBridgeCodec.parseAction("ai_now", null))
        assertEquals(LiveAction.Answer, LiveBridgeCodec.parseAction("answer", "{}"))
        assertEquals(LiveAction.Hangup, LiveBridgeCodec.parseAction("hangup", "{}"))
        assertEquals(LiveAction.TakeOver, LiveBridgeCodec.parseAction("take_over", "{}"))
        assertEquals(LiveAction.Minimize, LiveBridgeCodec.parseAction("minimize", "{}"))
        assertEquals(LiveAction.DismissPromo, LiveBridgeCodec.parseAction("dismiss_promo", "{}"))

        val trOn = LiveBridgeCodec.parseAction("set_translate", "{\"on\":true}")
        assertEquals(LiveAction.SetTranslate(true), trOn)
        val trOff = LiveBridgeCodec.parseAction("set_translate", "{\"on\":false}")
        assertEquals(LiveAction.SetTranslate(false), trOff)
        assertNull(LiveBridgeCodec.parseAction("set_translate", "{\"on\":\"nope\"}"))

        val note = LiveBridgeCodec.parseAction("send_note", "{\"text\":\"  我今天在家\\n\u202E  \"}")
        assertEquals(LiveAction.SendNote("我今天在家"), note)
        assertNull(LiveBridgeCodec.parseAction("send_note", "{\"text\":\"  \u202A\\n  \"}"))
        assertEquals(
            LiveAction.SendNote("hi", "lc_a"),
            LiveBridgeCodec.parseAction("send_note", "{\"text\":\"hi\",\"call\":\"lc_a\"}"),
        )
        assertEquals(LiveAction.SendNote("hi", null), LiveBridgeCodec.parseAction("send_note", "{\"text\":\"hi\",\"call\":\"\"}"))
        assertNull(LiveBridgeCodec.parseAction("unknown_action", "{}"))
    }

    @Test
    fun notify_settings_codec_round_trips_with_notify_settings_store() {
        val kv = MemoryNotifyKv()
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "on", "true"))
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "secs", "99"))
        assertTrue(NotifySettingsStore.set(kv, "scam", "style", "banner"))
        assertTrue(NotifySettingsStore.set(kv, "summary", "sound", "false"))
        assertTrue(NotifySettingsStore.set(kv, "live", "translate", "off"))

        val loaded = NotifySettingsStore.load(kv)
        val json = NotifySettingsCodec.encodeJson(
            settings = loaded,
            canOverlay = true,
            canPromote = false,
            canFullScreenIntent = true,
            sdkInt = 35,
            diag = diag(),
        )
        val obj = LiveJson.parse(json) as LiveJson.Obj
        assertTrue((obj.map["ring_preview_on"] as LiveJson.Bool).value)
        assertEquals("8", (obj.map["ring_preview_secs"] as LiveJson.Num).raw)
        assertEquals("off", (obj.map["live_translate"] as LiveJson.Str).value)
        assertNull(obj.map["vendor_island"])
        val events = (obj.map["events"] as LiveJson.Obj).map
        val scam = (events["scam"] as LiveJson.Obj).map
        assertEquals("banner", (scam["style"] as LiveJson.Str).value)
        val summary = (events["summary"] as LiveJson.Obj).map
        assertFalse((summary["sound"] as LiveJson.Bool).value)
    }

    private fun diag(
        enabled: Boolean = true,
        dnd: Boolean = false,
        ringer: String = "normal",
        channels: Map<NotifyEvent, ChannelDiag> = NotifyEvent.entries.associateWith {
            ChannelDiag("bageo_${NotifyDefaults.eventKey(it)}_demo_v1", blocked = false, popBlocked = false, soundOff = false)
        },
    ) = NotifyDiagnostics(enabled, dnd, ringer, dailySound = true, aiMode = true, channels = channels)

    private fun encode(
        settings: NotifySettings = NotifySettingsStore.load(MemoryNotifyKv()),
        canOverlay: Boolean = true,
        canPromote: Boolean = false,
        canFull: Boolean = true,
        sdk: Int = 35,
        d: NotifyDiagnostics = diag(),
    ): Map<String, LiveJson.Json> =
        (LiveJson.parse(NotifySettingsCodec.encodeJson(settings, canOverlay, canPromote, canFull, sdk, d)) as LiveJson.Obj).map

    private fun ev(root: Map<String, LiveJson.Json>, key: String) = ((root["events"] as LiveJson.Obj).map[key] as LiveJson.Obj).map

    @Test
    fun notify_settings_keep_every_old_field_and_add_the_diagnostics() {
        val root = encode(d = diag(dnd = true, ringer = "vibrate"))
        for (k in listOf(
            "events", "live_translate", "ring_preview_on", "ring_preview_secs", "can_overlay", "can_promote",
            "can_full_screen_intent", "sdk_int", "notif_enabled", "dnd_blocking", "ringer_mode", "daily_sound", "ai_mode",
        )) {
            assertNotNull(k, root[k])
        }
        assertTrue((root["notif_enabled"] as LiveJson.Bool).value)
        assertTrue((root["dnd_blocking"] as LiveJson.Bool).value)
        assertEquals("vibrate", (root["ringer_mode"] as LiveJson.Str).value)
        assertTrue((root["daily_sound"] as LiveJson.Bool).value)
        assertTrue((root["ai_mode"] as LiveJson.Bool).value)
        assertEquals(8, (root["events"] as LiveJson.Obj).map.size)
        for (e in NotifyEvent.entries) {
            val m = ev(root, NotifyDefaults.eventKey(e))
            for (k in listOf(
                "on", "style", "sound", "vibrate", "lock",
                "channel_id", "channel_blocked", "channel_pop_blocked", "channel_sound_off", "effective_style",
            )) {
                assertNotNull("${NotifyDefaults.eventKey(e)}.$k", m[k])
            }
            assertEquals("bageo_${NotifyDefaults.eventKey(e)}_demo_v1", (m["channel_id"] as LiveJson.Str).value)
        }
        // Defaults on a phone where everything is allowed.
        assertEquals("float", (ev(root, "ai_live")["effective_style"] as LiveJson.Str).value)
        assertEquals("full", (ev(root, "important_call")["effective_style"] as LiveJson.Str).value)
        assertEquals("tray", (ev(root, "summary")["effective_style"] as LiveJson.Str).value)
        assertEquals("banner", (ev(root, "errand_result")["effective_style"] as LiveJson.Str).value)
    }

    @Test
    fun effective_style_shows_what_blocks_a_setting() {
        assertEquals("off", (ev(encode(d = diag(enabled = false)), "urgent")["effective_style"] as LiveJson.Str).value)
        val blocked = diag().let { d ->
            d.copy(channels = d.channels + (NotifyEvent.SCAM to ChannelDiag("c", blocked = true, popBlocked = false, soundOff = false)))
        }
        val scam = ev(encode(d = blocked), "scam")
        assertTrue((scam["channel_blocked"] as LiveJson.Bool).value)
        assertEquals("off", (scam["effective_style"] as LiveJson.Str).value)
        val lowered = diag().let { d ->
            d.copy(channels = d.channels + (NotifyEvent.ERRAND_RESULT to ChannelDiag("c", blocked = false, popBlocked = true, soundOff = true)))
        }
        val errand = ev(encode(d = lowered), "errand_result")
        assertTrue((errand["channel_pop_blocked"] as LiveJson.Bool).value)
        assertTrue((errand["channel_sound_off"] as LiveJson.Bool).value)
        assertEquals("tray", (errand["effective_style"] as LiveJson.Str).value)
        assertEquals("banner", (ev(encode(canOverlay = false), "ai_live")["effective_style"] as LiveJson.Str).value)
        assertEquals("banner", (ev(encode(canFull = false), "important_call")["effective_style"] as LiveJson.Str).value)
        assertEquals("live_chip", (ev(encode(canPromote = true, sdk = 36), "ai_live")["effective_style"] as LiveJson.Str).value)
        val kv = MemoryNotifyKv()
        assertTrue(NotifySettingsStore.set(kv, "reminder", "on", "false"))
        assertEquals("off", (ev(encode(settings = NotifySettingsStore.load(kv)), "reminder")["effective_style"] as LiveJson.Str).value)
    }

    @Test
    fun preview_sample_falls_back_and_keeps_every_script() {
        val empty = NotifyPreviewCodec.parse(null)
        assertEquals(NotifyPreviewSample("", "", "", ""), empty)
        assertEquals(empty, NotifyPreviewCodec.parse(""))
        assertEquals(empty, NotifyPreviewCodec.parse("not json"))
        assertEquals("0912-345-678", NotifyPreviewCodec.SAMPLE_CALLER)
        val s = NotifyPreviewCodec.parse(
            "{\"title\":\"緊急來電\",\"body\":\"مرحبا \uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67\\u0007\",\"caller\":\"0912-345-678\",\"name\":\"Demo\"}",
        )
        assertEquals("緊急來電", s.title)
        assertEquals("مرحبا \uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67", s.body)
        assertEquals("0912-345-678", s.caller)
        assertEquals("Demo", s.name)
        val long = NotifyPreviewCodec.parse("{\"title\":\"" + "a".repeat(500) + "\"}")
        assertEquals(80, long.title.length)
    }

    @Test
    fun call_preview_rules_match_full_screen_targets_and_android_16_live_chip() {
        val full = EventSetting(on = true, style = "full", sound = true, vibrate = true, lock = "system")
        val floatStyle = EventSetting(on = true, style = "float", sound = true, vibrate = false, lock = "system")
        val hiddenFull = full.copy(lock = "hidden")

        val aiFull = CallPreviewRules.prepare(NotifyEvent.AI_LIVE, full, sdkInt = 35, canPromote = false, canFullScreen = true, popLow = false)
        assertEquals(PreviewTarget.LIVE_PREVIEW, aiFull.target)
        assertTrue(aiFull.launchFullScreen)
        assertFalse(aiFull.requestPromotedChip)

        val aiNoFsi = CallPreviewRules.prepare(NotifyEvent.AI_LIVE, full, sdkInt = 35, canPromote = false, canFullScreen = false, popLow = false)
        assertFalse(aiNoFsi.launchFullScreen)

        val aiLockedHidden = CallPreviewRules.prepare(
            NotifyEvent.AI_LIVE,
            hiddenFull,
            sdkInt = 35,
            canPromote = false,
            canFullScreen = true,
            popLow = false,
            screenLocked = true,
        )
        assertFalse(aiLockedHidden.launchFullScreen)

        val aiChip = CallPreviewRules.prepare(NotifyEvent.AI_LIVE, floatStyle, sdkInt = 36, canPromote = true, canFullScreen = true, popLow = false)
        assertTrue(aiChip.requestPromotedChip)
        assertFalse(aiChip.tryFloatCard)

        val aiFloatFallback = CallPreviewRules.prepare(NotifyEvent.AI_LIVE, floatStyle, sdkInt = 36, canPromote = false, canFullScreen = true, popLow = false)
        assertFalse(aiFloatFallback.requestPromotedChip)
        assertTrue(aiFloatFallback.tryFloatCard)

        val ownerFull = CallPreviewRules.prepare(NotifyEvent.URGENT, full, sdkInt = 36, canPromote = true, canFullScreen = true, popLow = false)
        assertEquals(PreviewTarget.OWNER_CALL, ownerFull.target)
        assertTrue(ownerFull.launchFullScreen)
        assertFalse(ownerFull.requestPromotedChip)

        val ownerBannerDelivery = CallPreviewRules.delivery(NotifyEvent.IMPORTANT_CALL, full.copy(style = "banner"), popLow = false, cardDrawn = false)
        assertFalse(ownerBannerDelivery.quietCopy)
        assertTrue(ownerBannerDelivery.appSound)
        assertTrue(ownerBannerDelivery.appVibrate)

        val ownerCardDelivery = CallPreviewRules.delivery(NotifyEvent.URGENT, floatStyle, popLow = false, cardDrawn = true)
        assertTrue(ownerCardDelivery.quietCopy)
        assertTrue(ownerCardDelivery.appSound)
        assertFalse(ownerCardDelivery.appVibrate)
    }
}
