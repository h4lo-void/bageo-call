// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class NotificationEnhancersTest {
    private fun inputs(
        sdk: Int = 36,
        maker: String = "Google",
        brand: String = "google",
        vendor: String = "auto",
        dismissed: Boolean = false,
        canPost: Boolean? = true,
        seen: Boolean = false,
        protocol: Int = 0,
        canShow: Boolean? = null,
        vivo: Boolean? = null,
        pending: Boolean = false,
    ) = IslandRoute.Inputs(sdk, maker, brand, vendor, dismissed, canPost, seen, protocol, canShow, vivo, pending)

    @Test
    fun live_updates_need_android_16_and_count_only_when_read_back() {
        val old = IslandRoute.plan(inputs(sdk = 35))
        assertFalse(old.liveUpdate)
        assertFalse(old.promoted)

        val asked = IslandRoute.plan(inputs())
        assertTrue(asked.liveUpdate)
        assertFalse(asked.promoted)

        assertTrue(IslandRoute.plan(inputs(seen = true)).promoted)
        assertTrue(IslandRoute.plan(inputs(seen = false, pending = true)).promoted)
        assertFalse(IslandRoute.plan(inputs(seen = true, canPost = false)).promoted)
        assertFalse(IslandRoute.plan(inputs(seen = false, canPost = false, pending = true)).promoted)
        assertFalse(IslandRoute.plan(inputs(seen = true, canPost = null)).promoted)
    }

    @Test
    fun short_critical_text_fits_android_16_chip_in_many_scripts() {
        fun state(name: String, verdict: LiveVerdict? = null) = LiveState(
            call = "c1",
            recordId = "r1",
            instanceId = 1L,
            phase = LivePhase.AI_ANSWERING,
            mode = "ai",
            callerNumber = "0912 345 678",
            callerName = name,
            region = null,
            kind = null,
            last = null,
            lines = emptyList(),
            verdict = verdict,
            aiSpeaking = true,
            startedAtMs = 1_000L,
            ringEndsAtMs = 0L,
            ownerLang = "zh-TW",
            rtl = false,
            labels = emptyMap(),
            translateActive = false,
            translateDismissed = false,
            notes = emptyList(),
            noteNotice = null,
        )
        // Unknown caller name falls back to AI label.
        assertEquals("AI", LiveChipText.shortCriticalText(state(""), "AI", "疑似詐騙"))
        // High/medium scam verdict overrides caller name for immediate warning.
        val scam = LiveVerdict("scam", null, "Scam", null, "high", false, false)
        assertEquals("疑似詐騙", LiveChipText.shortCriticalText(state("王小明", scam), "AI", "疑似詐騙"))
        assertEquals("Scam", LiveChipText.shortCriticalText(state("Alexander", scam), "AI", "Scam"))
        // Low-confidence scam keeps caller name.
        val lowScam = LiveVerdict("scam", null, "Scam", null, "low", false, false)
        assertEquals("王小明", LiveChipText.shortCriticalText(state("王小明", lowScam), "AI", "疑似詐騙"))
        // Multi-script names never exceed 7 graphemes or split clusters.
        for (sample in listOf(
            "王小明先生來電",
            "Alexander Hamilton",
            "김민준님전화",
            "ヤマダタロウ",
            "Александр",
            "Αλέξανδρος",
            "محمد عبدالله",
            "שָׁלוֹם עוֹלָם",
            "नमस्ते जी",
            "สวัสดีครับผม",
            "👨\u200D👩\u200D👧\u200D👦Family",
            "e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301",
        )) {
            val out = LiveChipText.shortCriticalText(state(sample), "AI", "Scam")
            assertTrue(sample, out.isNotEmpty())
            assertTrue(sample, Graphemes.count(out) <= 7)
            assertTrue(sample, sample.startsWith(out))
            assertWholeGraphemes(sample, out)
        }
    }

    @Test
    fun a_dismissed_live_update_is_not_requested_again() {
        val p = IslandRoute.plan(inputs(dismissed = true, seen = true))
        assertFalse(p.liveUpdate)
        assertFalse(p.promoted)
    }

    @Test
    fun other_brands_use_the_standard_route_only() {
        for ((maker, brand) in listOf(
            "samsung" to "samsung",
            "OnePlus" to "OnePlus",
            "OPPO" to "OPPO",
            "realme" to "realme",
            "HONOR" to "HONOR",
            "HUAWEI" to "HUAWEI",
            "motorola" to "motorola",
            "Nothing" to "Nothing",
        )) {
            val p = IslandRoute.plan(inputs(maker = maker, brand = brand, protocol = 3, canShow = true, vivo = true))
            assertTrue(maker, p.liveUpdate)
            assertFalse(maker, p.miui)
            assertFalse(maker, p.vivo)
            assertNull(maker, p.vendor)
        }
    }

    @Test
    fun xiaomi_focus_on_by_default_and_counted_only_when_the_system_says_yes() {
        val unknown = IslandRoute.plan(inputs(sdk = 35, maker = "Xiaomi", brand = "Redmi", protocol = 3))
        assertTrue(unknown.miui)
        assertEquals("miui", unknown.vendor)
        assertFalse(unknown.promoted)

        assertTrue(IslandRoute.plan(inputs(sdk = 35, maker = "Xiaomi", brand = "POCO", protocol = 2, canShow = true)).promoted)
        assertFalse(IslandRoute.plan(inputs(sdk = 35, maker = "Xiaomi", brand = "Xiaomi", protocol = 3, canShow = false)).promoted)
        // No focus notifications on this system, or the owner turned vendor islands off.
        assertFalse(IslandRoute.plan(inputs(sdk = 35, maker = "Xiaomi", brand = "Xiaomi", protocol = 0)).miui)
        assertFalse(IslandRoute.plan(inputs(sdk = 35, maker = "Xiaomi", brand = "Xiaomi", protocol = 3, vendor = "off")).miui)
    }

    @Test
    fun vivo_on_by_default_but_never_counted_as_shown() {
        val p = IslandRoute.plan(inputs(sdk = 35, maker = "vivo", brand = "iQOO"))
        assertTrue(p.vivo)
        assertEquals("vivo", p.vendor)
        assertFalse(p.promoted)
        assertTrue(IslandRoute.plan(inputs(sdk = 35, maker = "vivo", brand = "vivo", vivo = true)).vivo)
        assertFalse(IslandRoute.plan(inputs(sdk = 35, maker = "vivo", brand = "vivo", vivo = false)).vivo)
        assertFalse(IslandRoute.plan(inputs(sdk = 35, maker = "vivo", brand = "vivo", vendor = "off")).vivo)
        // Settings default keeps vendor islands on.
        assertEquals("auto", NotifyDefaults.settings().vendorIsland)
    }

    @Test
    fun miui_param_has_the_documented_keys_and_fits_3072_bytes() {
        val json = MiuiFocus.param(
            MiuiFocus.Content(
                title = "王小明",
                content = "看起來是送貨通知",
                aodTitle = "AI 正在聽",
                startMs = 1_735_000_003_000,
                nowMs = 1_735_000_010_000,
                actionCount = 2,
                highlightArgb = null,
            ),
        )
        assertTrue(json.toByteArray(Charsets.UTF_8).size <= MiuiFocus.MAX_BYTES)
        val root = LiveJson.parse(json) as LiveJson.Obj
        val v2 = root.map["param_v2"] as LiveJson.Obj
        assertEquals("bageo_call", (v2.map["business"] as LiveJson.Str).value)
        assertEquals("王小明", (v2.map["ticker"] as LiveJson.Str).value)
        val island = v2.map["param_island"] as LiveJson.Obj
        assertNotNull(island.map["bigIslandArea"])
        assertNotNull(island.map["smallIslandArea"])
        val chat = v2.map["chatInfo"] as LiveJson.Obj
        assertEquals(MiuiFocus.PIC_PROFILE, (chat.map["picProfile"] as LiveJson.Str).value)
        assertEquals("看起來是送貨通知", (chat.map["content"] as LiveJson.Str).value)
        val actions = (v2.map["actions"] as LiveJson.Arr).items
        assertEquals(2, actions.size)
        assertEquals("miui.focus.action_bageo_1", ((actions[0] as LiveJson.Obj).map["action"] as LiveJson.Str).value)
        assertTrue(MiuiFocus.actionKey(0).startsWith("miui.focus.action_"))
        assertTrue(MiuiFocus.PIC_ISLAND.startsWith("miui.focus.pic_"))
        assertEquals("miui.focus.param", MiuiFocus.KEY_PARAM)
        assertEquals("miui.focus.pics", MiuiFocus.KEY_PICS)
        assertEquals("miui.focus.actions", MiuiFocus.KEY_ACTIONS)
    }

    @Test
    fun miui_param_shrinks_long_text_without_breaking_characters() {
        val samples = listOf(
            "👨\u200D👩\u200D👧\u200D👦".repeat(400),
            "สวัสดีครับ".repeat(300),
            "مَرْحَبًا بِكَ".repeat(300),
            "नमस्ते".repeat(400),
            "Grundstücksverkehrsgenehmigungszuständigkeitsübertragungsverordnung ".repeat(60),
            "🇹🇼🇯🇵".repeat(500),
        )
        for (s in samples) {
            val json = MiuiFocus.param(MiuiFocus.Content(s, s, s, 1L, 2L, 3, 0xFFB3261E.toInt()))
            assertTrue(s.take(12), json.toByteArray(Charsets.UTF_8).size <= MiuiFocus.MAX_BYTES)
            val v2 = (LiveJson.parse(json) as LiveJson.Obj).map["param_v2"] as LiveJson.Obj
            val title = (v2.map["ticker"] as LiveJson.Str).value
            assertTrue(s.startsWith(title))
            assertWholeGraphemes(s, title)
            val island = v2.map["param_island"] as LiveJson.Obj
            assertEquals("#B3261E", (island.map["highlightColor"] as LiveJson.Str).value)
        }
    }

    @Test
    fun miui_follows_template_12_and_island_template_6() {
        val json = MiuiFocus.param(MiuiFocus.Content("陳大文先生來電", "", "AI 正在聽", 1L, 2L, 1, null))
        val v2 = (LiveJson.parse(json) as LiveJson.Obj).map["param_v2"] as LiveJson.Obj
        val island = v2.map["param_island"] as LiveJson.Obj
        val big = island.map["bigIslandArea"] as LiveJson.Obj
        val left = big.map["imageTextInfoLeft"] as LiveJson.Obj
        assertEquals("1", (left.map["type"] as LiveJson.Num).raw)
        val text = left.map["textInfo"] as LiveJson.Obj
        // About four Chinese characters on each side of the island.
        assertEquals("陳大文先", (text.map["title"] as LiveJson.Str).value)
        val digits = big.map["sameWidthDigitInfo"] as LiveJson.Obj
        val timer = digits.map["timerInfo"] as LiveJson.Obj
        assertEquals("1", (timer.map["timerType"] as LiveJson.Num).raw)
        assertNotNull((island.map["smallIslandArea"] as LiveJson.Obj).map["picInfo"])
        // Template 12: IM component (avatar, title, and content or a timer) plus buttons.
        val chat = v2.map["chatInfo"] as LiveJson.Obj
        assertEquals("陳大文先生來電", (chat.map["title"] as LiveJson.Str).value)
        assertNull(chat.map["content"])
        assertNotNull(chat.map["timerInfo"])
        assertEquals(1, (v2.map["actions"] as LiveJson.Arr).items.size)

        val latin = MiuiFocus.param(MiuiFocus.Content("Unknown number", "x", "x", 1L, 2L, 0, null))
        val lv2 = (LiveJson.parse(latin) as LiveJson.Obj).map["param_v2"] as LiveJson.Obj
        val lbig = (lv2.map["param_island"] as LiveJson.Obj).map["bigIslandArea"] as LiveJson.Obj
        val ltext = (lbig.map["imageTextInfoLeft"] as LiveJson.Obj).map["textInfo"] as LiveJson.Obj
        assertEquals("Unknown", (ltext.map["title"] as LiveJson.Str).value)
        assertNull(lv2.map["actions"])
    }

    @Test
    fun island_width_counts_wide_characters_twice() {
        assertEquals("王小明打", Graphemes.takeWidth("王小明打來了", 8))
        assertEquals("김민준님", Graphemes.takeWidth("김민준님 전화", 8))
        assertEquals("宅配です", Graphemes.takeWidth("宅配ですよ", 8))
        assertEquals("Alexande", Graphemes.takeWidth("Alexander", 8))
        assertEquals("محمد عبد", Graphemes.takeWidth("محمد عبدالله", 8))
        assertEquals("👨\u200D👩\u200D👧ab", Graphemes.takeWidth("👨\u200D👩\u200D👧abcdefg", 4))
        assertEquals("王小明a", Graphemes.takeWidth("王小明a王", 8))
        assertEquals("", Graphemes.takeWidth("王", 1))
        assertEquals("ab", Graphemes.takeWidth("ab", 8))
        for (s in listOf("สวัสดีครับ", "नमस्ते", "e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301e\u0301", "🇹🇼🇯🇵🇰🇷🇺🇸🇫🇷")) {
            val cut = Graphemes.takeWidth(s, 8)
            assertTrue(s, s.startsWith(cut))
            assertWholeGraphemes(s, cut)
        }
    }

    @Test
    fun tell_ai_reply_box_matches_the_native_receiver() {
        assertEquals("com.pixelcallai.streamer.live.LiveNoteReceiver", TellAiAction.RECEIVER_CLASS)
        assertEquals("live_do", TellAiAction.EXTRA_DO)
        assertEquals("note", TellAiAction.DO_NOTE)
        assertEquals("live_note", TellAiAction.KEY_NOTE)
    }

    @Test
    fun graphemes_are_cut_whole_in_many_scripts() {
        val cases = listOf(
            "e\u0301e\u0301e\u0301",
            "👍🏽👍🏽👍🏽",
            "👨\u200D👩\u200D👧ab",
            "🇹🇼🇯🇵🇰🇷",
            "สวัสดีครับ",
            "مَرْحَبًا",
            "שָׁלוֹם",
            "नमस्ते",
            "안녕하세요",
            "宅配です",
            "Привет",
        )
        for (s in cases) {
            for (n in 1..6) {
                val cut = Graphemes.take(s, n)
                assertTrue(s, s.startsWith(cut))
                assertWholeGraphemes(s, cut)
            }
        }
        assertEquals("👍🏽", Graphemes.take("👍🏽👍🏽", 1))
        assertEquals("👨\u200D👩\u200D👧", Graphemes.take("👨\u200D👩\u200D👧ab", 1))
        assertEquals("🇹🇼", Graphemes.take("🇹🇼🇯🇵", 1))
        assertEquals("e\u0301", Graphemes.take("e\u0301x", 1))
        assertEquals("", Graphemes.take("abc", 0))
        assertEquals("abc", Graphemes.take("abc", 9))
        assertEquals(2, Graphemes.count("🇹🇼🇯🇵"))
    }

    private fun assertWholeGraphemes(full: String, cut: String) {
        if (cut.length >= full.length || cut.isEmpty()) return
        val next = full.codePointAt(cut.length)
        val prev = full.codePointBefore(cut.length)
        assertFalse("cut after ZWJ in $full", prev == 0x200D)
        assertFalse("cut before ZWJ in $full", next == 0x200D)
        assertFalse("cut before a modifier in $full", next in 0x1F3FB..0x1F3FF || next in 0xFE00..0xFE0F)
        val type = Character.getType(next).toByte()
        assertFalse(
            "cut before a combining mark in $full",
            type == Character.NON_SPACING_MARK || type == Character.COMBINING_SPACING_MARK || type == Character.ENCLOSING_MARK,
        )
        assertFalse("lone surrogate in $full", Character.isHighSurrogate(cut.last()))
    }

    @Test
    fun vivo_extras_follow_the_document_keys() {
        val first = VivoSuperx.extras(VivoSuperx.Content(true, 1, "+1 555 0123", "AI 正在聽", true, CapsuleTint.NORMAL.argb))
        assertEquals(0, first["notification.superx.operation"])
        assertEquals(1, first["notification.superx.template"])
        assertEquals(VivoSuperx.SCENE, first["notification.superx.scene"])
        assertEquals(true, first["notification.superx.showNotify"])
        assertEquals(VivoSuperx.ClickRef, first["notification.superx.clickResp"])
        for (k in listOf("baseInfos", "infos", "shortInfos", "capsule", "island")) {
            assertTrue(k, first["notification.superx.$k"] is Map<*, *>)
        }
        val base = first["notification.superx.baseInfos"] as Map<*, *>
        assertEquals("+1 555 0123", base["notification.superx.baseInfos.title"])
        val capsule = first["notification.superx.capsule"] as Map<*, *>
        assertEquals(1, capsule["notification.superx.capsule.state"])
        val island = first["notification.superx.island"] as Map<*, *>
        assertEquals(1, island["island.superx.leftTemplate"])
        assertEquals(1, island["island.superx.rightTemplate"])
        assertEquals(1, (island["island.superx.rightInfo"] as Map<*, *>)["island.superx.rightInfo.waveState"])
        // clickResp only works with islandClick 1; it opens Bageo's card.
        assertEquals(1, island["island.superx.islandClick"])
        assertEquals(VivoSuperx.ClickRef, island["island.superx.clickResp"])
        for (key in first.keys) assertTrue(key, key.startsWith("notification.superx."))

        val next = VivoSuperx.extras(VivoSuperx.Content(false, 2, "+1 555 0100", "x", false, CapsuleTint.SCAM.argb))
        assertEquals(1, next["notification.superx.operation"])
        assertEquals(2, next["notification.superx.changedRecord"])
        assertEquals(CapsuleTint.SCAM.argb, (next["notification.superx.capsule"] as Map<*, *>)["notification.superx.capsule.bgColor"])
    }

    @Test
    fun capsule_colour_follows_the_verdict() {
        fun v(kind: String, conf: String, urgent: Boolean) = LiveVerdict(kind, null, "h", null, conf, urgent, false)
        assertEquals(CapsuleTint.NORMAL, CapsuleTint.of(null))
        assertEquals(CapsuleTint.SCAM, CapsuleTint.of(v("scam", "high", false)))
        assertEquals(CapsuleTint.SCAM, CapsuleTint.of(v("scam", "medium", true)))
        assertEquals(CapsuleTint.NORMAL, CapsuleTint.of(v("scam", "low", false)))
        assertEquals(CapsuleTint.URGENT, CapsuleTint.of(v("scenario", "high", true)))
        assertEquals(CapsuleTint.NORMAL, CapsuleTint.of(v("scenario", "high", false)))
    }

    @Test
    fun golden_scam_verdict_turns_the_capsule_red() {
        val lines = File("../../crates/agent/tests/live_events.golden.jsonl").readLines(Charsets.UTF_8).filter { it.isNotBlank() }
        var cursor = SeqCursor()
        val tints = mutableListOf<CapsuleTint>()
        for (line in lines) {
            val (got, next) = LiveFrames.ingest(line, cursor)
            cursor = next
            val ev = (got as? Ingest.Event)?.event as? LiveEvent.Verdict ?: continue
            val w = ev.verdict
            tints += CapsuleTint.of(LiveVerdict(w.kind, w.scenario, w.headline, w.advice, w.confidence, w.urgent, w.released))
        }
        assertTrue(tints.contains(CapsuleTint.SCAM))
        assertTrue(tints.contains(CapsuleTint.NORMAL))
    }

    @Test
    fun floating_window_rules() {
        fun d(
            phase: LivePhase? = LivePhase.AI_ANSWERING,
            on: Boolean = true,
            style: String = "float",
            canDraw: Boolean = true,
            locked: Boolean = false,
            bageo: Boolean = false,
            promoted: Boolean = false,
            open: Boolean = false,
        ) = FloatRules.decide(FloatRules.Inputs(phase, on, style, canDraw, locked, bageo, promoted, open))

        assertEquals(FloatRules.Show.CAPSULE, d())
        assertEquals(FloatRules.Show.CARD, d(open = true))
        assertEquals(FloatRules.Show.NONE, d(phase = LivePhase.RINGING))
        assertEquals(FloatRules.Show.NONE, d(phase = LivePhase.ENDED))
        assertEquals(FloatRules.Show.NONE, d(phase = null))
        assertEquals(FloatRules.Show.NONE, d(style = "banner"))
        assertEquals(FloatRules.Show.NONE, d(on = false))
        assertEquals(FloatRules.Show.NONE, d(canDraw = false))
        assertEquals(FloatRules.Show.NONE, d(locked = true, open = true))
        assertEquals(FloatRules.Show.NONE, d(bageo = true))
        // System chip or vendor island on screen: no capsule, but a tap on it still opens the card.
        assertEquals(FloatRules.Show.NONE, d(promoted = true))
        assertEquals(FloatRules.Show.CARD, d(promoted = true, open = true))
    }

    @Test
    fun passive_cards_close_by_themselves_and_decisions_stay() {
        for (e in listOf(NotifyEvent.SUMMARY, NotifyEvent.ERRAND_RESULT)) {
            val ms = FloatEvents.autoDismissMs(e)
            assertNotNull(ms)
            assertTrue(ms!! in 8_000L..10_000L)
        }
        for (e in listOf(NotifyEvent.URGENT, NotifyEvent.AI_QUESTION, NotifyEvent.IMPORTANT_CALL)) {
            assertNull(FloatEvents.autoDismissMs(e))
        }
    }
}
