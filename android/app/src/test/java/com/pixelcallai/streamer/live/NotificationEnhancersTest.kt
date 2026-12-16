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
        dismissed: Boolean = false,
        canPost: Boolean? = true,
        seen: Boolean = false,
        pending: Boolean = false,
    ) = LiveUpdateRoute.Inputs(sdk, dismissed, canPost, seen, pending)

    @Test
    fun live_updates_need_android_16_and_count_only_when_read_back() {
        val old = LiveUpdateRoute.plan(inputs(sdk = 35))
        assertFalse(old.liveUpdate)
        assertFalse(old.promoted)

        val asked = LiveUpdateRoute.plan(inputs())
        assertTrue(asked.liveUpdate)
        assertFalse(asked.promoted)

        assertTrue(LiveUpdateRoute.plan(inputs(seen = true)).promoted)
        assertTrue(LiveUpdateRoute.plan(inputs(seen = false, pending = true)).promoted)
        assertFalse(LiveUpdateRoute.plan(inputs(seen = true, canPost = false)).promoted)
        assertFalse(LiveUpdateRoute.plan(inputs(seen = false, canPost = false, pending = true)).promoted)
        assertFalse(LiveUpdateRoute.plan(inputs(seen = true, canPost = null)).promoted)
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
        val p = LiveUpdateRoute.plan(inputs(dismissed = true, seen = true))
        assertFalse(p.liveUpdate)
        assertFalse(p.promoted)
    }

    @Test
    fun older_android_never_counts_as_shown_so_the_own_capsule_is_used() {
        val p = LiveUpdateRoute.plan(inputs(sdk = 35, canPost = true, seen = true, pending = true))
        assertFalse(p.liveUpdate)
        assertFalse(p.promoted)
    }

    @Test
    fun chip_width_counts_wide_characters_twice() {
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
        // System chip on screen: no capsule, but a tap on it still opens the card.
        assertEquals(FloatRules.Show.NONE, d(promoted = true))
        assertEquals(FloatRules.Show.CARD, d(promoted = true, open = true))
    }

    @Test
    fun route_matrix_covers_api_26_31_34_35_and_36_promoted_and_not_promoted() {
        // API 26 (Android 8): standard BigText ongoing notification + chronometer.
        val api26FloatOk = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 26, promoted = false, style = "float", canDrawOverlay = true))
        assertEquals(LiveCallRoute.OngoingStyle.STANDARD_BIG_TEXT, api26FloatOk.ongoingStyle)
        assertEquals(LiveCallRoute.TopSurface.APP_FLOATING_CAPSULE, api26FloatOk.topSurface)
        assertTrue(api26FloatOk.useChronometer)
        assertTrue(api26FloatOk.showFloatingCapsule)

        val api26FloatNoPerm = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 26, promoted = false, style = "float", canDrawOverlay = false))
        assertEquals(LiveCallRoute.OngoingStyle.STANDARD_BIG_TEXT, api26FloatNoPerm.ongoingStyle)
        assertEquals(LiveCallRoute.TopSurface.NOTIFICATION_ONLY, api26FloatNoPerm.topSurface)
        assertTrue(api26FloatNoPerm.useChronometer)
        assertFalse(api26FloatNoPerm.showFloatingCapsule)

        // API 26 never becomes a system Live Update chip even if promoted=true is passed.
        val api26BogusPromo = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 26, promoted = true, style = "float", canDrawOverlay = true))
        assertEquals(LiveCallRoute.OngoingStyle.STANDARD_BIG_TEXT, api26BogusPromo.ongoingStyle)
        assertEquals(LiveCallRoute.TopSurface.APP_FLOATING_CAPSULE, api26BogusPromo.topSurface)
        assertTrue(api26BogusPromo.showFloatingCapsule)

        // API 31 (Android 12), API 34 (Android 14), API 35 (Android 15): CallStyle + chronometer.
        for (sdk in listOf(31, 34, 35)) {
            val floatOk = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = sdk, promoted = false, style = "float", canDrawOverlay = true))
            assertEquals("sdk=$sdk", LiveCallRoute.OngoingStyle.CALL_STYLE, floatOk.ongoingStyle)
            assertEquals("sdk=$sdk", LiveCallRoute.TopSurface.APP_FLOATING_CAPSULE, floatOk.topSurface)
            assertTrue("sdk=$sdk", floatOk.useChronometer)
            assertTrue("sdk=$sdk", floatOk.showFloatingCapsule)

            val floatNoPerm = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = sdk, promoted = false, style = "float", canDrawOverlay = false))
            assertEquals("sdk=$sdk", LiveCallRoute.OngoingStyle.CALL_STYLE, floatNoPerm.ongoingStyle)
            assertEquals("sdk=$sdk", LiveCallRoute.TopSurface.NOTIFICATION_ONLY, floatNoPerm.topSurface)
            assertFalse("sdk=$sdk", floatNoPerm.showFloatingCapsule)

            for (style in listOf("banner", "full", "tray")) {
                val nonFloat = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = sdk, promoted = false, style = style, canDrawOverlay = true))
                assertEquals("sdk=$sdk style=$style", LiveCallRoute.OngoingStyle.CALL_STYLE, nonFloat.ongoingStyle)
                assertEquals("sdk=$sdk style=$style", LiveCallRoute.TopSurface.NOTIFICATION_ONLY, nonFloat.topSurface)
                assertFalse("sdk=$sdk style=$style", nonFloat.showFloatingCapsule)
            }
        }

        // API 36 (Android 16) promoted: system Live Updates chip wins; never shows a second floating capsule.
        for (style in listOf("float", "banner", "full", "tray")) {
            for (overlay in listOf(true, false)) {
                val promo = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 36, promoted = true, style = style, canDrawOverlay = overlay))
                assertEquals("style=$style overlay=$overlay", LiveCallRoute.OngoingStyle.CALL_STYLE, promo.ongoingStyle)
                assertEquals("style=$style overlay=$overlay", LiveCallRoute.TopSurface.SYSTEM_LIVE_CHIP, promo.topSurface)
                assertTrue(promo.useChronometer)
                assertFalse("never two capsules", promo.showFloatingCapsule)
            }
        }

        // API 36 (Android 16) NOT promoted: same fallback as API 31-35.
        val api36NotPromoFloatOk = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 36, promoted = false, style = "float", canDrawOverlay = true))
        assertEquals(LiveCallRoute.OngoingStyle.CALL_STYLE, api36NotPromoFloatOk.ongoingStyle)
        assertEquals(LiveCallRoute.TopSurface.APP_FLOATING_CAPSULE, api36NotPromoFloatOk.topSurface)
        assertTrue(api36NotPromoFloatOk.showFloatingCapsule)

        val api36NotPromoFloatNoPerm = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 36, promoted = false, style = "float", canDrawOverlay = false))
        assertEquals(LiveCallRoute.OngoingStyle.CALL_STYLE, api36NotPromoFloatNoPerm.ongoingStyle)
        assertEquals(LiveCallRoute.TopSurface.NOTIFICATION_ONLY, api36NotPromoFloatNoPerm.topSurface)
        assertFalse(api36NotPromoFloatNoPerm.showFloatingCapsule)

        val api36NotPromoBanner = LiveCallRoute.decide(LiveCallRoute.Inputs(sdk = 36, promoted = false, style = "banner", canDrawOverlay = true))
        assertEquals(LiveCallRoute.TopSurface.NOTIFICATION_ONLY, api36NotPromoBanner.topSurface)
        assertFalse(api36NotPromoBanner.showFloatingCapsule)
    }

    @Test
    fun ongoing_notice_text_builds_cleanly_in_every_script() {
        val noLines = LiveNoticeText.build("+1 202-555-0100", "AI is listening", "", emptyList())
        assertEquals("+1 202-555-0100", noLines.title)
        assertNull(noLines.subText)
        assertEquals("AI is listening", noLines.contentText)
        assertEquals("AI is listening", noLines.bigText)

        val withLines = LiveNoticeText.build(
            who = "+1 555-0100",
            status = "AI is speaking",
            verdict = "",
            recentLines = listOf("Caller · Hello", "AI · Hi, how can I help?"),
        )
        assertEquals("+1 555-0100", withLines.title)
        assertEquals("AI is speaking", withLines.subText)
        assertEquals("AI · Hi, how can I help?", withLines.contentText)
        assertEquals("Caller · Hello\nAI · Hi, how can I help?", withLines.bigText)

        val withVerdict = LiveNoticeText.build(
            who = "王小明",
            status = "AI 正在聽",
            verdict = "疑似詐騙 · 別給驗證碼",
            recentLines = listOf("對方 · 請唸出簡訊驗證碼"),
        )
        assertEquals("王小明", withVerdict.title)
        assertEquals("疑似詐騙 · 別給驗證碼", withVerdict.subText)
        assertEquals("對方 · 請唸出簡訊驗證碼", withVerdict.contentText)
        assertEquals("AI 正在聽\n對方 · 請唸出簡訊驗證碼", withVerdict.bigText)

        // Multi-script lines (Arabic RTL, Hebrew RTL, Devanagari, Thai, Cyrillic, Greek, ZWJ emoji).
        val scripts = listOf(
            "المتصل · مرحبا، لدي طرد لك",
            "מתקשר · שָׁלוֹם עוֹלָם",
            "कॉलर · नमस्ते, आपका पार्सल",
            "อีกฝ่าย · สวัสดีมีพัสดุมาส่งครับ",
            "Собеседник · Здравствуйте",
            "Καλών · Καλημέρα",
            "Caller · e\u0301 👨\u200D👩\u200D👧\u200D👦",
        )
        for (line in scripts) {
            val f = LiveNoticeText.build("+44 7700 900123", "AI is listening", "", listOf(line))
            assertEquals(line, f.contentText)
            assertEquals(line, f.bigText)
        }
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
