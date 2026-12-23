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

/** The hub's state machine and actions ([LiveHubCore], [LiveHubEngine]) on the golden file and made-up frames. */
class LiveCallHubTest {
    private var now = 1_735_000_000_000L
    private val core = LiveHubCore { now }

    @Test
    fun replay_clock_starts_at_pickup_and_survives_another_open() {
        assertTrue(core.ingest(ring("demo"), fromReplay = true))
        now += 6000
        assertTrue(core.ingest(open("demo", 2), fromReplay = true))
        assertEquals(now, core.state!!.startedAtMs)
        now += 7000
        assertTrue(core.ingest(open("demo", 3), fromReplay = true))
        assertEquals("00:07", LiveText.clock(now - core.state!!.startedAtMs))
        assertEquals("00:00", LiveText.clock(-1))
        assertEquals("59:59", LiveText.clock(3_599_000))
        assertEquals("1:00:00", LiveText.clock(3_600_000))
    }

    private fun ev(call: String, seq: Int, t: String, rest: String = ""): String =
        "{\"type\":\"live_event\",\"v\":1,\"call\":\"$call\",\"seq\":$seq,\"t\":\"$t\"${if (rest.isEmpty()) "" else ",$rest"}}"

    private fun ring(call: String, seq: Int = 1, aiAfter: Long = 3000, lang: String = "zh-TW", dir: String = "ltr") =
        ev(call, seq, "ring", "\"caller\":{\"number\":\"0912345678\",\"name\":\"\",\"region\":\"tw\",\"kind\":\"mobile\"},\"last\":null,\"ai_after_ms\":$aiAfter,\"lang\":\"$lang\",\"dir\":\"$dir\",\"ui\":{\"btn_reject\":\"x\"}")

    private fun open(call: String, seq: Int, record: String = "rec_$call") =
        ev(call, seq, "open", "\"record_id\":\"$record\",\"started_at\":\"2026-12-12T10:00:03+08:00\",\"mode\":\"incoming\",\"caller\":{\"number\":\"0912345678\",\"name\":\"\",\"region\":\"tw\",\"kind\":\"mobile\"},\"lang\":\"zh-TW\",\"dir\":\"ltr\",\"ui\":{\"who_caller\":\"對方\"}")

    private fun line(call: String, seq: Int, id: String, who: String, text: String, final: Boolean = true, extra: String = "") =
        ev(call, seq, "line", "\"id\":\"$id\",\"who\":\"$who\",\"text\":\"$text\",\"final\":$final$extra")

    @Test
    fun golden_call_replays_into_the_expected_state() {
        val lines = golden().filter { it.contains("\"lc_1735000000123\"") }
        var s: LiveState? = null
        val phases = mutableListOf<LivePhase>()
        for (l in lines) {
            assertTrue(core.ingest(l))
            s = core.state
            phases += s!!.phase
            if (s.phase == LivePhase.AI_ANSWERING && s.aiSpeaking) {
                assertEquals("rec_demo_1", s.recordId)
                assertEquals("Hello, I have a parcel for you. Is anyone home?", s.lines.first { it.id == "l1" }.text)
                assertTrue(s.lines.first { it.id == "l1" }.final)
                assertEquals(Who.OWNER, s.lines.first { it.id == "n1" }.who)
                assertEquals("delivery", s.verdict?.scenario)
                assertEquals("看起來是送貨通知", s.verdict?.headline)
                assertEquals("對方", s.labels["who_caller"])
                assertEquals("拒接", s.labels["btn_reject"])
            }
        }
        assertEquals(LivePhase.RINGING, phases.first())
        assertTrue(LivePhase.AI_ANSWERING in phases)
        assertEquals(LivePhase.ENDED, s!!.phase)
        assertFalse(s.aiSpeaking)
        // One line per id: the second "l1" replaced the first.
        assertEquals(2, s.lines.size)
    }

    @Test
    fun repeated_seq_and_unknown_version_are_dropped() {
        val r = ring("lc_a")
        assertTrue(core.ingest(r))
        assertFalse(core.ingest(r))
        assertFalse(core.ingest(open("lc_a", 2).replace("\"v\":1", "\"v\":2")))
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertTrue(core.ingest(open("lc_a", 2)))
        assertEquals(LivePhase.AI_ANSWERING, core.state?.phase)
    }

    private fun talk(call: String, count: Int) {
        core.ingest(ring(call))
        core.ingest(open(call, 2))
        for (i in 1..count) core.ingest(line(call, 2 + i, "l$i", "caller", "sentence $i"))
    }

    @Test
    fun a_call_of_82_sentences_keeps_the_first_one() {
        talk("lc_long", 82)
        val lines = core.state!!.lines
        assertEquals(82, lines.size)
        assertEquals("l1", lines.first().id)
        assertEquals("l82", lines.last().id)
    }

    @Test
    fun a_reconnect_snapshot_of_the_last_40_keeps_the_lines_before_it() {
        talk("lc_re", 82)
        val window = (43..82).joinToString(",") { "{\"id\":\"l$it\",\"who\":\"caller\",\"text\":\"sentence $it\",\"final\":true}" }
        val partial = "{\"id\":\"l83\",\"who\":\"caller\",\"text\":\"ส่วน\",\"final\":false}"
        assertTrue(core.ingest(ev("lc_re", 85, "snapshot", "\"lines\":[$window,$partial],\"verdict\":null,\"speaking\":false")))
        val ids = core.state!!.lines.map { it.id }
        assertEquals((1..83).map { "l$it" }, ids)
        // A later snapshot that shares nothing keeps the finished lines and drops the unfinished one.
        val next = (90..91).joinToString(",") { "{\"id\":\"l$it\",\"who\":\"caller\",\"text\":\"مرحبا $it 👨‍👩‍👧\",\"final\":true}" }
        assertTrue(core.ingest(ev("lc_re", 86, "snapshot", "\"lines\":[$next],\"verdict\":null,\"speaking\":false")))
        assertEquals((1..82).map { "l$it" } + listOf("l90", "l91"), core.state!!.lines.map { it.id })
    }

    @Test
    fun past_2000_sentences_only_the_oldest_is_dropped() {
        talk("lc_huge", 2001)
        val lines = core.state!!.lines
        assertEquals(LiveHubCore.MAX_LINES, lines.size)
        assertEquals("l2", lines.first().id)
        assertEquals("l2001", lines.last().id)
    }

    @Test
    fun ring_then_ring_cancel_ends_without_open() {
        val cancelled = golden().filter { it.contains("\"lc_1735000000600\"") }
        for (l in cancelled) core.ingest(l)
        assertEquals(LivePhase.ENDED, core.state?.phase)
        assertNull(core.state?.recordId)
    }

    @Test
    fun a_late_end_of_the_last_call_does_not_close_the_new_one() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        core.ingest(ev("lc_a", 3, "end", "\"record_id\":\"rec_lc_a\",\"reason\":\"caller_hangup\",\"duration_ms\":1000"))
        core.ingest(ring("lc_b"))
        assertEquals("lc_b", core.state?.call)
        assertFalse(core.ingest(ev("lc_a", 9, "end", "\"record_id\":\"rec_lc_a\",\"reason\":\"error\",\"duration_ms\":0")))
        assertFalse(core.ingest(line("lc_a", 10, "l9", "caller", "old")))
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertEquals("lc_b", core.state?.call)
    }

    @Test
    fun a_ring_during_a_live_call_waits_until_that_call_ends() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        assertFalse(core.ingest(ring("lc_b")))
        assertEquals("lc_a", core.state?.call)
        core.ingest(ev("lc_a", 3, "end", "\"record_id\":\"rec_lc_a\",\"reason\":\"caller_hangup\",\"duration_ms\":1000"))
        assertEquals("lc_b", core.state?.call)
        assertEquals(LivePhase.RINGING, core.state?.phase)
    }

    @Test
    fun snapshot_replaces_the_state_and_keeps_the_owner_note_id() {
        core.ingest(ring("lc_s"))
        core.ingest(open("lc_s", 2))
        core.ingest(line("lc_s", 3, "l1", "caller", "old words"))
        val snap = ev(
            "lc_s", 4, "snapshot",
            "\"open\":{\"record_id\":\"rec_s\",\"started_at\":\"2026-12-12T10:00:03+08:00\",\"mode\":\"callback\",\"caller\":{\"number\":\"\",\"name\":\"\",\"region\":\"\",\"kind\":\"hidden\"},\"lang\":\"ar\",\"dir\":\"rtl\",\"ui\":{}}," +
                "\"lines\":[{\"id\":\"l2\",\"who\":\"caller\",\"text\":\"مرحبا، لدي طرد لك\",\"final\":true,\"lang\":\"ar\"},{\"id\":\"n1\",\"who\":\"owner\",\"text\":\"我在家\",\"final\":true,\"nid\":\"a1b2c3d4\"}]," +
                "\"verdict\":null,\"speaking\":true",
        )
        assertTrue(core.ingest(snap))
        val s = core.state!!
        // The line shown before the snapshot's window stays.
        assertEquals(listOf("l1", "l2", "n1"), s.lines.map { it.id })
        assertEquals("a1b2c3d4", s.lines[2].nid)
        assertTrue(s.rtl)
        assertEquals("callback", s.mode)
        assertTrue(s.aiSpeaking)
        assertEquals(LivePhase.AI_ANSWERING, s.phase)
        // A snapshot after a restart of the app (nothing on screen) opens the call too.
        val fresh = LiveHubCore { now }
        assertTrue(fresh.ingest(snap))
        assertEquals("rec_s", fresh.state?.recordId)
    }

    @Test
    fun owner_line_reads_the_note_id_and_acks_move_the_note() {
        core.ingest(ring("lc_n"))
        core.ingest(open("lc_n", 2))
        core.ingest(line("lc_n", 3, "n1", "owner", "我今天晚上 8 點才到家", extra = ",\"nid\":\"a1b2c3d4\""))
        assertEquals("a1b2c3d4", core.state!!.lines.single().nid)
        core.ingest(ev("lc_n", 4, "owner_note_ack", "\"nid\":\"a1b2c3d4\",\"status\":\"queued\",\"why\":null"))
        assertEquals(NoteStatus.QUEUED, core.state!!.notes.single().status)
        core.ingest(ev("lc_n", 5, "owner_note_ack", "\"nid\":\"a1b2c3d4\",\"status\":\"sent\",\"why\":null"))
        assertEquals(NoteStatus.SENT, core.state!!.notes.single().status)
        core.ingest(ev("lc_n", 6, "owner_note_ack", "\"nid\":\"e5f6a7b8\",\"status\":\"dropped\",\"why\":\"rate\""))
        val dropped = core.state!!.notes.first { it.nid == "e5f6a7b8" }
        assertEquals(NoteStatus.DROPPED, dropped.status)
        assertEquals("rate", dropped.why)
        assertEquals("note_dropped_other", core.state!!.noteNotice)
    }

    @Test
    fun ring_and_call_guards_close_a_stuck_state() {
        core.ingest(ring("lc_g", aiAfter = 3000))
        now += 3000 + LiveHubCore.RING_GRACE_MS - 1
        assertFalse(core.tick(telecomHasCall = true))
        now += 2
        assertTrue(core.tick(telecomHasCall = true))
        assertEquals(LivePhase.ENDED, core.state?.phase)

        val c2 = LiveHubCore { now }
        c2.ingest(ring("lc_h"))
        c2.ingest(open("lc_h", 2))
        assertFalse(c2.tick(telecomHasCall = false))
        now += 2_000
        assertFalse(c2.tick(telecomHasCall = false))
        now += 1_500
        assertTrue(c2.tick(telecomHasCall = false))
        assertEquals(LivePhase.ENDED, c2.state?.phase)
        now += LiveHubCore.ENDED_KEEP_MS + 1
        assertTrue(c2.tick(telecomHasCall = false))
        assertNull(c2.state)
    }

    @Test
    fun the_ring_preview_time_sets_when_the_ring_ends() {
        core.previewRing = { LiveFrames.previewRingMs(it, null) }
        core.ingest(ring("lc_p", aiAfter = 1000))
        assertEquals("at least 3 s", now + 3_000L, core.state!!.ringEndsAtMs)
        assertEquals(8_000L, LiveFrames.previewRingMs(8_000L, null))
        assertEquals("the time an older version stored", 6_000L, LiveFrames.previewRingMs(3_000L, 6))
        val off = LiveHubCore { now }
        off.ingest(ring("lc_q", aiAfter = 1000))
        assertEquals(now + 1_000L, off.state!!.ringEndsAtMs)
    }

    @Test
    fun send_note_that_finds_no_connection_fails_and_says_so() {
        val host = FakeHost(sendOk = false)
        val engine = LiveHubEngine(core, host, { now }) { "deadbeef" }
        core.ingest(ring("lc_f"))
        assertFalse(engine.act(LiveAction.SendNote("我在家")))
        core.ingest(open("lc_f", 2))
        assertFalse(engine.act(LiveAction.SendNote("  \n ")))
        assertFalse(engine.act(LiveAction.SendNote("我在家")))
        val note = core.state!!.notes.single()
        assertEquals(NoteStatus.FAILED, note.status)
        assertEquals("send_failed", note.why)
        assertEquals("note_send_failed", core.state!!.noteNotice)
        assertTrue(host.sent.isEmpty())

        host.sendOk = true
        assertTrue(engine.act(LiveAction.SendNote("Ich bin\nzu Hause \u202E")))
        assertEquals(NoteStatus.SENDING, core.state!!.notes.last().status)
        assertNull(core.state!!.noteNotice)
        assertEquals(
            "{\"type\":\"owner_note\",\"v\":1,\"call\":\"lc_f\",\"nid\":\"deadbeef\",\"text\":\"Ich bin zu Hause\",\"at\":$now}",
            host.sent.single(),
        )
    }

    @Test
    fun a_note_drafted_for_another_call_is_refused() {
        val host = FakeHost()
        val engine = LiveHubEngine(core, host, { now }) { "n1" }
        core.ingest(ring("lc_new"))
        core.ingest(open("lc_new", 2))
        assertFalse(engine.act(LiveAction.SendNote("Only for caller A", "lc_old")))
        assertTrue(core.state!!.notes.isEmpty())
        assertTrue(host.sent.isEmpty())
        assertTrue(engine.act(LiveAction.SendNote("Only for caller B", "lc_new")))
        assertEquals(1, host.sent.size)
        assertTrue(host.sent.single().contains("\"call\":\"lc_new\""))
    }

    @Test
    fun buttons_reach_the_phone_only_in_the_right_phase() {
        val host = FakeHost()
        val engine = LiveHubEngine(core, host, { now }) { "n" }
        assertFalse(engine.act(LiveAction.Reject))
        core.ingest(ring("lc_b"))
        assertTrue(engine.act(LiveAction.AiNow))
        assertFalse(engine.act(LiveAction.TakeOver))
        assertTrue(engine.act(LiveAction.Reject))
        assertEquals(listOf("aiNow", "reject"), host.calls)
        assertEquals(LivePhase.ENDED, core.state?.phase)

        val c2 = LiveHubCore { now }
        val e2 = LiveHubEngine(c2, host, { now }) { "n" }
        c2.ingest(ring("lc_c"))
        c2.ingest(open("lc_c", 2))
        assertFalse(e2.act(LiveAction.Answer))
        assertTrue(e2.act(LiveAction.TakeOver))
        assertEquals(LivePhase.OWNER_TOOK_OVER, c2.state?.phase)
        assertTrue(e2.act(LiveAction.SetTranslate(on = false)))
        assertTrue(c2.state!!.translateDismissed)
    }

    @Test
    fun a_replayed_call_simulates_the_agent_and_never_touches_the_phone() {
        val host = FakeHost()
        val engine = LiveHubEngine(core, host, { now }) { "cafe0001" }
        core.ingest(ring("lc_r"), fromReplay = true)
        core.ingest(open("lc_r", 2), fromReplay = true)
        assertTrue(engine.act(LiveAction.SendNote("我今天在家")))
        val owner = core.state!!.lines.last()
        assertEquals(Who.OWNER, owner.who)
        assertEquals("我今天在家", owner.text)
        assertEquals("cafe0001", owner.nid)
        assertEquals(NoteStatus.SENT, core.state!!.notes.single().status)
        // No phone call behind it: the Telecom guard does not end it.
        now += 10_000
        assertFalse(core.tick(telecomHasCall = false))
        assertTrue(engine.act(LiveAction.Hangup))
        assertEquals(LivePhase.ENDED, core.state?.phase)
        assertTrue(host.calls.isEmpty())
        assertTrue(host.sent.isEmpty())
    }

    @Test
    fun ended_call_drops_notes_still_waiting() {
        val engine = LiveHubEngine(core, FakeHost(), { now }) { "n1" }
        core.ingest(ring("lc_e"))
        core.ingest(open("lc_e", 2))
        engine.act(LiveAction.SendNote("8 pm"))
        core.ingest(ev("lc_e", 3, "end", "\"record_id\":\"\",\"reason\":\"ai_hangup\",\"duration_ms\":0"))
        val n = core.state!!.notes.single()
        assertEquals(NoteStatus.DROPPED, n.status)
        assertEquals("ended", n.why)
    }

    @Test
    fun lines_in_every_script_are_kept_as_sent() {
        core.ingest(ring("lc_m"))
        core.ingest(open("lc_m", 2))
        val texts = listOf(
            "สวัสดีมีพัสดุมาส่งครับ",
            "مرحبا، لدي طرد لك",
            "お荷物のお届けです",
            "택배입니다",
            "Ça va\u0301 👩‍👩‍👧 ok",
            "नमस्ते, आपका पार्सल",
        )
        texts.forEachIndexed { i, t -> core.ingest(line("lc_m", 3 + i, "l$i", "caller", t)) }
        assertEquals(texts, core.state!!.lines.map { it.text })
        val json = LiveStateJson.write(core.state)
        assertNotNull(LiveJson.parse(json))
        assertTrue(json.contains("مرحبا"))
        assertTrue(json.contains("\"phase\":\"ai_answering\""))
        assertEquals("", LiveStateJson.write(null))
    }

    @Test
    fun ui_labels_fill_words_a_call_did_not_send() {
        core.ingest("{\"type\":\"ui_labels\",\"v\":1,\"lang\":\"ar\",\"dir\":\"rtl\",\"labels\":{\"btn_ai\":\"دع الذكاء يرد\",\"btn_reject\":\"رفض\"}}")
        core.ingest(ring("lc_l", lang = "", dir = "rtl"))
        val s = core.state!!
        assertEquals("دع الذكاء يرد", s.labels["btn_ai"])
        // The call's own word wins.
        assertEquals("x", s.labels["btn_reject"])
        assertEquals("ar", s.ownerLang)
        assertTrue(s.rtl)
    }

    private fun end(call: String, seq: Int) =
        ev(call, seq, "end", "\"record_id\":\"rec_$call\",\"reason\":\"caller_hangup\",\"duration_ms\":1000")

    @Test
    fun a_waiting_call_that_hung_up_is_never_shown() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        assertFalse(core.ingest(ring("lc_b")))
        assertFalse(core.ingest(ring("lc_c")))
        assertEquals(listOf("lc_b", "lc_c"), core.queuedCalls())
        // Each waiting call hears its own cancel or end; the call on screen is untouched.
        assertFalse(core.ingest(ev("lc_b", 2, "ring_cancel", "\"reason\":\"caller_hangup\"")))
        assertFalse(core.ingest(end("lc_c", 2)))
        assertEquals(LivePhase.AI_ANSWERING, core.state?.phase)
        assertTrue(core.queuedCalls().isEmpty())
        assertTrue(core.ingest(end("lc_a", 3)))
        assertEquals("lc_a", core.state?.call)
        assertEquals(LivePhase.ENDED, core.state?.phase)
    }

    @Test
    fun waiting_rings_are_shown_oldest_first_and_a_run_out_ring_is_skipped() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        core.ingest(ring("lc_b"))
        core.ingest(ring("lc_c", aiAfter = 60_000))
        core.ingest(end("lc_a", 3))
        assertEquals("lc_b", core.state?.call)
        assertEquals(listOf("lc_c"), core.queuedCalls())
        core.ingest(ev("lc_b", 2, "ring_cancel", "\"reason\":\"caller_hangup\""))
        assertEquals("lc_c", core.state?.call)
        assertEquals(LivePhase.RINGING, core.state?.phase)

        val c2 = LiveHubCore { now }
        c2.ingest(ring("lc_x"))
        c2.ingest(open("lc_x", 2))
        c2.ingest(ring("lc_y", aiAfter = 1_000))
        now += 1_000 + LiveHubCore.RING_GRACE_MS + 1
        c2.ingest(end("lc_x", 3))
        assertEquals("lc_x", c2.state?.call)
        assertEquals(LivePhase.ENDED, c2.state?.phase)
        assertTrue(c2.queuedCalls().isEmpty())
    }

    @Test
    fun only_the_newest_waiting_calls_are_kept() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        for (i in 1..LiveHubCore.MAX_QUEUED + 2) core.ingest(ring("lc_q$i"))
        assertEquals((3..LiveHubCore.MAX_QUEUED + 2).map { "lc_q$it" }, core.queuedCalls())
    }

    @Test
    fun another_call_open_or_snapshot_waits_while_this_call_is_on() {
        core.ingest(ring("lc_a"))
        core.ingest(open("lc_a", 2))
        core.ingest(line("lc_a", 3, "l1", "caller", "first call"))
        assertFalse(core.ingest(open("lc_b", 1)))
        assertFalse(core.ingest(line("lc_b", 2, "l1", "caller", "second call")))
        val snap = ev(
            "lc_c", 1, "snapshot",
            "\"open\":{\"record_id\":\"rec_c\",\"started_at\":\"2026-12-12T10:00:03+08:00\",\"mode\":\"incoming\",\"caller\":{\"number\":\"\",\"name\":\"\",\"region\":\"\",\"kind\":\"hidden\"},\"lang\":\"en\",\"dir\":\"ltr\",\"ui\":{}}," +
                "\"lines\":[],\"verdict\":null,\"speaking\":false",
        )
        assertFalse(core.ingest(snap))
        assertEquals("lc_a", core.state?.call)
        assertEquals(listOf("first call"), core.state!!.lines.map { it.text })
        assertEquals(listOf("lc_b", "lc_c"), core.queuedCalls())
        // This call ends: the waiting call comes up with what it said meanwhile.
        core.ingest(end("lc_a", 4))
        assertEquals("lc_b", core.state?.call)
        assertEquals(LivePhase.AI_ANSWERING, core.state?.phase)
        assertEquals(listOf("second call"), core.state!!.lines.map { it.text })
        // Once the call on screen has ended, another call's open takes the screen at once.
        core.ingest(end("lc_b", 3))
        assertEquals("lc_c", core.state?.call)
        core.ingest(end("lc_c", 2))
        assertTrue(core.ingest(open("lc_d", 1)))
        assertEquals("lc_d", core.state?.call)
    }

    @Test
    fun a_decline_the_phone_refuses_keeps_the_ring_and_says_so() {
        val host = FakeHost(rejectOk = false)
        val engine = LiveHubEngine(core, host, { now }) { "n" }
        core.ingest(ring("lc_r"))
        assertFalse(engine.act(LiveAction.Reject))
        assertEquals(listOf("reject"), host.calls)
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertEquals(LiveHubCore.NOTICE_REJECT_FAILED, core.state?.noteNotice)
        // The AI answers as planned: the notice goes with the ring.
        core.ingest(open("lc_r", 2))
        assertEquals(LivePhase.AI_ANSWERING, core.state?.phase)
        assertNull(core.state?.noteNotice)
    }

    @Test
    fun a_decline_that_fails_later_brings_the_ring_back() {
        val host = FakeHost()
        val engine = LiveHubEngine(core, host, { now }) { "n" }
        core.ingest(ring("lc_a"))
        core.ingest(ring("lc_b"))
        assertEquals(listOf("lc_b"), core.queuedCalls())
        assertTrue(engine.act(LiveAction.Reject))
        // Closed at once; the waiting call takes the screen.
        assertEquals("lc_b", core.state?.call)
        assertTrue(core.undoReject(0L))
        assertEquals("lc_a", core.state?.call)
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertEquals(LiveHubCore.NOTICE_REJECT_FAILED, core.state?.noteNotice)
        assertEquals(listOf("lc_b"), core.queuedCalls())
        assertFalse(core.undoReject(0L))
        core.ingest(ev("lc_a", 2, "ring_cancel", "\"reason\":\"caller_hangup\""))
        assertEquals("lc_b", core.state?.call)

        // A decline that worked is not undone for another call.
        val c2 = LiveHubCore { now }
        val e2 = LiveHubEngine(c2, host, { now }) { "n" }
        c2.ingest(ring("lc_c"), ringInstance = 7L)
        assertTrue(e2.act(LiveAction.Reject))
        assertFalse(c2.undoReject(8L))
        assertEquals(LivePhase.ENDED, c2.state?.phase)
    }

    @Test
    fun an_answer_the_phone_refuses_keeps_the_ring_and_says_so() {
        val host = FakeHost(answerOk = false)
        val engine = LiveHubEngine(core, host, { now }) { "n" }
        core.ingest(ring("lc_p"))
        assertFalse(engine.act(LiveAction.Answer))
        assertEquals(listOf("answer"), host.calls)
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertEquals(LiveHubCore.NOTICE_ANSWER_FAILED, core.state?.noteNotice)
        // A second try that works closes the ring.
        host.answerOk = true
        assertTrue(engine.act(LiveAction.Answer))
        assertEquals(LivePhase.ENDED, core.state?.phase)
        // The AI answered meanwhile (another call): the notice goes with the ring.
        val c2 = LiveHubCore { now }
        val e2 = LiveHubEngine(c2, FakeHost(answerOk = false), { now }) { "n" }
        c2.ingest(ring("lc_q"))
        assertFalse(e2.act(LiveAction.Answer))
        c2.ingest(open("lc_q", 2))
        assertEquals(LivePhase.AI_ANSWERING, c2.state?.phase)
        assertNull(c2.state?.noteNotice)
    }

    @Test
    fun an_answer_that_fails_later_brings_the_ring_back() {
        val host = FakeHost()
        val engine = LiveHubEngine(core, host, { now }) { "n" }
        core.ingest(ring("lc_a"), ringInstance = 5L)
        assertTrue(engine.act(LiveAction.Answer))
        // Closed at once, not when the agent says so.
        assertEquals(LivePhase.ENDED, core.state?.phase)
        // A decline's undo does not bring back a ring that was picked up.
        assertFalse(core.undoReject(5L))
        assertTrue(core.undoAnswer(5L))
        assertEquals("lc_a", core.state?.call)
        assertEquals(LivePhase.RINGING, core.state?.phase)
        assertEquals(LiveHubCore.NOTICE_ANSWER_FAILED, core.state?.noteNotice)
        assertFalse(core.undoAnswer(5L))

        // A pick-up that failed for another call does not bring this one back.
        val c2 = LiveHubCore { now }
        val e2 = LiveHubEngine(c2, host, { now }) { "n" }
        c2.ingest(ring("lc_c"), ringInstance = 7L)
        assertTrue(e2.act(LiveAction.Answer))
        assertFalse(c2.undoAnswer(8L))
        assertEquals(LivePhase.ENDED, c2.state?.phase)
    }

    @Test
    fun notice_button_intents_map_to_hub_actions() {
        assertEquals(LiveAction.Reject, LiveIntents.actionOf(LiveIntents.DO_REJECT, null))
        assertEquals(LiveAction.Hangup, LiveIntents.actionOf(LiveIntents.DO_HANGUP, null))
        assertEquals(LiveAction.AiNow, LiveIntents.actionOf(LiveIntents.DO_AI_NOW, null))
        assertEquals(LiveAction.Answer, LiveIntents.actionOf(LiveIntents.DO_ANSWER, null))
        assertEquals(LiveAction.TakeOver, LiveIntents.actionOf(LiveIntents.DO_TAKE_OVER, null))
        assertEquals(LiveAction.SendNote("hello"), LiveIntents.actionOf(LiveIntents.DO_NOTE, "hello"))
        assertNull(LiveIntents.actionOf(LiveIntents.DO_NOTE, "   "))
    }

    private class FakeHost(var sendOk: Boolean = true, var rejectOk: Boolean = true, var answerOk: Boolean = true) : LiveHubHost {
        val calls = mutableListOf<String>()
        val sent = mutableListOf<String>()

        override fun reject(instanceId: Long): Boolean = rejectOk.also { calls += "reject" }

        override fun aiNow(): Boolean = true.also { calls += "aiNow" }

        override fun answer(instanceId: Long): Boolean = answerOk.also { calls += "answer" }

        override fun hangup(instanceId: Long): Boolean = true.also { calls += "hangup" }

        override fun takeOver(): Boolean = true.also { calls += "takeOver" }

        override fun sendControl(json: String): Boolean {
            if (sendOk) sent += json
            return sendOk
        }

        override fun telecomHasCall(): Boolean = true

        override fun ringingInstance(): Long = 0L
    }

    private fun golden(): List<String> {
        val file = File("../../crates/agent/tests/live_events.golden.jsonl")
        assertTrue("golden file missing from ${File(".").absolutePath}", file.isFile)
        return file.readLines().filter { it.isNotBlank() }
    }
}
