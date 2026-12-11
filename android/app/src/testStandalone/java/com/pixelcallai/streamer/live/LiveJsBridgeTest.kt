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
    fun encode_null_state_returns_empty_string() {
        assertEquals("", LiveStateJson.encode(null))
    }

    @Test
    fun encode_live_state_preserves_multilingual_owner_notes_and_verdict() {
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
            verdict = LiveVerdict("scenario", "delivery", "看起來是送貨通知", "不用急著接", "high", false, false),
            aiSpeaking = true,
            startedAtMs = 1735000003000L,
            ringEndsAtMs = 1735000006000L,
            ownerLang = "zh-TW",
            rtl = false,
            labels = mapOf("who_owner_note" to "你告訴 AI"),
            translateActive = true,
            translateDismissed = false,
            notes = listOf(NoteState("nid1", NoteStatus.SENT, null)),
            noteNotice = null,
        )

        val encoded = LiveStateJson.encode(state)
        val parsed = LiveJson.parse(encoded) as? LiveJson.Obj
        assertNotNull(parsed)
        assertEquals("lc_1735000000123", (parsed!!.map["call"] as LiveJson.Str).value)
        assertEquals("AI_ANSWERING", (parsed.map["phase"] as LiveJson.Str).value)
        assertEquals("true", ((parsed.map["ai_speaking"] as LiveJson.Bool).value).toString())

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
        assertEquals("SENT", ((notes[0] as LiveJson.Obj).map["status"] as LiveJson.Str).value)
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
        )
        val obj = LiveJson.parse(json) as LiveJson.Obj
        assertTrue((obj.map["ring_preview_on"] as LiveJson.Bool).value)
        assertEquals("8", (obj.map["ring_preview_secs"] as LiveJson.Num).raw)
        assertEquals("off", (obj.map["live_translate"] as LiveJson.Str).value)
        assertEquals("auto", (obj.map["vendor_island"] as LiveJson.Str).value)
        val events = (obj.map["events"] as LiveJson.Obj).map
        val scam = (events["scam"] as LiveJson.Obj).map
        assertEquals("banner", (scam["style"] as LiveJson.Str).value)
        val summary = (events["summary"] as LiveJson.Obj).map
        assertFalse((summary["sound"] as LiveJson.Bool).value)
    }
}
