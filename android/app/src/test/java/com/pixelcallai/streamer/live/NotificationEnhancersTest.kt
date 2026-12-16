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
