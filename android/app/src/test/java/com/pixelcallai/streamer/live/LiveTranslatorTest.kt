// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which lines get translated ([LiveTranslatorRules]) and how a translation lands in the state ([LiveHubCore]). */
class LiveTranslatorTest {
    private fun state(owner: String, vararg lines: LiveLine, dismissed: Boolean = false, phase: LivePhase = LivePhase.AI_ANSWERING) = LiveState(
        call = "lc_t", recordId = "rec_t", instanceId = 0L, phase = phase, mode = "incoming",
        callerNumber = "0912345678", callerName = "", region = "tw", kind = "mobile", last = null,
        lines = lines.toList(), verdict = null, aiSpeaking = false, startedAtMs = 0L, ringEndsAtMs = 0L,
        ownerLang = owner, rtl = false, labels = emptyMap(), translateActive = false,
        translateDismissed = dismissed, notes = emptyList(), noteNotice = null,
    )

    private fun l(id: String, who: Who, text: String, lang: String? = null, final: Boolean = true) =
        LiveLine(id, who, text, final, lang, tr = null)

    @Test
    fun same_language_lines_are_not_translated() {
        val s = state(
            "zh-TW",
            l("a", Who.CALLER, "包裹放管理室可以嗎", "zh-TW"),
            l("b", Who.CALLER, "好的谢谢", "zh-CN"),
            l("c", Who.CALLER, "你好", "cmn"),
            l("d", Who.CALLER, "Hello there", "en"),
        )
        assertEquals(listOf("d"), LiveTranslatorRules.pick(s, "auto", emptySet()).map { it.id })
        assertTrue(LiveTranslatorRules.sameLanguage("pt-BR", "pt"))
        assertFalse(LiveTranslatorRules.sameLanguage(null, "en"))
        assertFalse(LiveTranslatorRules.sameLanguage("ja", "ko"))
    }

    @Test
    fun short_cjk_lines_and_ai_lines_are_translated_owner_and_carrier_are_not() {
        val s = state(
            "en",
            l("1", Who.CALLER, "包裹放哪"),
            l("2", Who.CALLER, "宅配です"),
            l("3", Who.CALLER, "택배입니다"),
            l("4", Who.AI, "我今天剛好在家"),
            l("5", Who.OWNER, "我在家"),
            l("6", Who.CARRIER, "您撥的是國際電話"),
            l("7", Who.CALLER, "สวัสดีมีพัสดุมาส่งครับ"),
            l("8", Who.CALLER, "مرحبا، لدي طرد لك"),
        )
        assertEquals(listOf("1", "2", "3", "4", "7", "8"), LiveTranslatorRules.pick(s, "auto", emptySet()).map { it.id })
    }

    @Test
    fun unfinished_empty_and_already_asked_lines_are_skipped() {
        val s = state(
            "en",
            l("1", Who.CALLER, "お荷物の", final = false),
            l("2", Who.CALLER, "…？！ 。"),
            l("3", Who.CALLER, "👍"),
            l("4", Who.CALLER, "お荷物のお届けです"),
        )
        val asked = setOf(LiveTranslatorRules.key("lc_t", s.lines[3]))
        assertTrue(LiveTranslatorRules.pick(s, "auto", asked).isEmpty())
        assertEquals(listOf("4"), LiveTranslatorRules.pick(s, "auto", emptySet()).map { it.id })
        assertTrue(LiveTranslatorRules.hasWords("e\u0301"))
        assertFalse(LiveTranslatorRules.hasWords(" ، . ! "))
    }

    @Test
    fun off_and_turned_off_for_this_call_translate_nothing() {
        val line = l("1", Who.CALLER, "Hello", "en")
        assertTrue(LiveTranslatorRules.pick(state("ja", line), "off", emptySet()).isEmpty())
        assertTrue(LiveTranslatorRules.pick(state("ja", line, dismissed = true), "auto", emptySet()).isEmpty())
        assertTrue(LiveTranslatorRules.pick(state("ja", line, phase = LivePhase.RINGING), "auto", emptySet()).isEmpty())
        assertEquals(1, LiveTranslatorRules.pick(state("ja", line), "auto", emptySet()).size)
    }

    @Test
    fun translating_turns_on_with_the_first_foreign_line_only() {
        val core = LiveHubCore { 0L }
        core.ingest(frame(1, "ring", "\"caller\":{\"number\":\"\",\"name\":\"\",\"region\":\"\",\"kind\":\"hidden\"},\"last\":null,\"ai_after_ms\":3000,\"lang\":\"zh-TW\",\"dir\":\"ltr\",\"ui\":{}"))
        core.ingest(frame(2, "open", "\"record_id\":\"r\",\"started_at\":\"\",\"mode\":\"incoming\",\"caller\":{\"number\":\"\",\"name\":\"\",\"region\":\"\",\"kind\":\"hidden\"},\"lang\":\"zh-TW\",\"dir\":\"ltr\",\"ui\":{}"))
        core.ingest(frame(3, "line", "\"id\":\"l1\",\"who\":\"caller\",\"text\":\"你好\",\"final\":true"))
        assertFalse(core.state!!.translateActive)
        // Nothing came back for a same-language line: still off.
        assertFalse(core.applyTranslations("lc_x", emptyList()))
        core.ingest(frame(4, "line", "\"id\":\"l2\",\"who\":\"caller\",\"text\":\"I have a parcel\",\"final\":true,\"lang\":\"en\""))
        assertTrue(core.applyTranslations("lc_x", listOf(Triple("l2", "I have a parcel", "我有你的包裹"))))
        assertTrue(core.state!!.translateActive)
        assertEquals("我有你的包裹", core.state!!.lines[1].tr)
        // A translation of words the line no longer has is dropped; another call's is too.
        assertFalse(core.applyTranslations("lc_x", listOf(Triple("l1", "old text", "舊的"))))
        assertFalse(core.applyTranslations("lc_other", listOf(Triple("l1", "你好", "hi"))))
        // The owner turns it off for this call: it stays active, shown off.
        core.setTranslateDismissed(true)
        assertTrue(core.state!!.translateActive)
        assertTrue(core.state!!.translateDismissed)
        assertEquals("I have a parcel", LiveText.shownText(core.state!!, core.state!!.lines[1]))
        core.setTranslateDismissed(false)
        assertEquals("我有你的包裹", LiveText.shownText(core.state!!, core.state!!.lines[1]))
        // A new version of the line drops its old translation.
        core.ingest(frame(5, "line", "\"id\":\"l2\",\"who\":\"caller\",\"text\":\"I have a parcel for you\",\"final\":true,\"lang\":\"en\""))
        assertEquals(null, core.state!!.lines[1].tr)
    }

    private fun frame(seq: Int, t: String, rest: String) =
        "{\"type\":\"live_event\",\"v\":1,\"call\":\"lc_x\",\"seq\":$seq,\"t\":\"$t\",$rest}"
}
