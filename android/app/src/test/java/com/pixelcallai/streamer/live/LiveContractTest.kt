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

/**
 * Reads the golden event file. Gradle runs this with the working directory
 * `android/app`, so the file is two levels up.
 */
class LiveContractTest {
    @Test
    fun golden_file_round_trips_and_ingests_in_order() {
        val lines = goldenLines()
        assertTrue(lines.size >= 8)
        var cursor = SeqCursor()
        val byCall = linkedMapOf<String, MutableList<String>>()
        for (line in lines) {
            assertEquals(line, LiveFrames.canonical(line))
            val (got, next) = LiveFrames.ingest(line, cursor)
            val event = (got as? Ingest.Event)?.event
            assertNotNull(event)
            cursor = next
            byCall.getOrPut(event!!.call) { mutableListOf() }.add(event.t)
        }
        assertEquals(
            listOf("ring", "open", "line", "line", "verdict", "line", "speak", "end"),
            byCall["lc_1735000000123"],
        )
        val main = LiveFrames.ingest(lines[0], SeqCursor()).first as Ingest.Event
        val ring = main.event as LiveEvent.Ring
        assertEquals("0912345678", ring.caller.number)
        assertEquals("zh-TW", ring.lang)
        assertEquals("ltr", ring.dir)
        assertEquals("拒接", ring.ui["btn_reject"])
        assertEquals("normal", ring.last?.flag)
    }

    @Test
    fun unknown_version_and_repeated_seq_are_ignored() {
        val first = goldenLines().first()
        val (got, cursor) = LiveFrames.ingest(first, SeqCursor())
        assertTrue(got is Ingest.Event)
        val (again, same) = LiveFrames.ingest(first, cursor)
        assertTrue(again is Ingest.Ignored)
        assertEquals(cursor, same)
        val newer = first.replace("\"v\":1", "\"v\":2")
        val (bad, still) = LiveFrames.ingest(newer, SeqCursor())
        assertTrue(bad is Ingest.Ignored)
        assertEquals(SeqCursor(), still)
        assertTrue(LiveFrames.ingest("{", SeqCursor()).first is Ingest.Ignored)
    }

    @Test
    fun short_plots_cover_scam_ja_ar_th_and_cancel_without_open() {
        val lines = goldenLines()
        val byCall = linkedMapOf<String, MutableList<LiveEvent>>()
        var cursor = SeqCursor()
        for (line in lines) {
            val (got, next) = LiveFrames.ingest(line, cursor)
            val event = (got as Ingest.Event).event
            byCall.getOrPut(event.call) { mutableListOf() }.add(event)
            cursor = next
        }
        val scam = byCall.getValue("lc_1735000000200").filterIsInstance<LiveEvent.Verdict>().single()
        assertEquals("scam", scam.verdict.kind)
        assertEquals("high", scam.verdict.confidence)
        val ja = byCall.getValue("lc_1735000000300").filterIsInstance<LiveEvent.Line>().single()
        assertEquals("ja", ja.line.lang)
        assertTrue(ja.line.text.contains("お荷物"))
        val ar = byCall.getValue("lc_1735000000400").filterIsInstance<LiveEvent.Ring>().single()
        assertEquals("rtl", ar.dir)
        assertEquals("ar", ar.lang)
        val th = byCall.getValue("lc_1735000000500").filterIsInstance<LiveEvent.Line>().single()
        assertEquals("th", th.line.lang)
        assertFalse(th.line.text.contains(' '))
        val cancelled = byCall.getValue("lc_1735000000600")
        assertEquals(listOf("ring", "ring_cancel"), cancelled.map { it.t })
        assertTrue(cancelled.none { it.t == "open" })
    }

    @Test
    fun a_late_end_from_another_call_is_not_for_the_current_one() {
        assertTrue(LiveFrames.keepForCurrent("ring", "new", "current"))
        assertTrue(LiveFrames.keepForCurrent("open", "new", null))
        assertTrue(LiveFrames.keepForCurrent("snapshot", "new", "current"))
        assertFalse(LiveFrames.keepForCurrent("end", "old", "current"))
        assertFalse(LiveFrames.keepForCurrent("line", "old", null))
        assertTrue(LiveFrames.keepForCurrent("line", "current", "current"))
    }

    @Test
    fun defaults_match_the_decided_table() {
        val table = NotifyDefaults.table()
        assertEquals("false", table["n.ring_preview.on"])
        assertEquals("6", table["n.ring_preview.secs"])
        assertEquals(6, LiveFrames.clampRingPreviewSecs(6))
        assertEquals(3, LiveFrames.clampRingPreviewSecs(1))
        assertEquals(8, LiveFrames.clampRingPreviewSecs(99))
        assertEquals("tray", table["n.scam.style"])
        assertEquals("float", table["n.ai_live.style"])
        assertEquals("full", table["n.important_call.style"])
        assertEquals("full", table["n.urgent.style"])
        assertEquals("tray", table["n.summary.style"])
        assertEquals("on", table["n.summary.sound"])
        assertEquals("banner", table["n.errand_result.style"])
        assertEquals("banner", table["n.ai_question.style"])
        assertEquals("tray", table["n.reminder.style"])
        assertEquals("auto", table["n.live.translate"])
        assertEquals("auto", table["n.island.vendor"])
        assertFalse(LiveFrames.OWNER_NOTE_BLOCKED_DURING_STALL)
        val settings = NotifyDefaults.settings()
        assertFalse(settings.ringPreviewOn)
        assertEquals("tray", settings.events.getValue(NotifyEvent.SCAM).style)
        assertEquals("bageo_live_call", NotifyPolicy.currentChannelId(NotifyEvent.AI_LIVE))
        assertEquals("bageo_owner_calls", NotifyPolicy.currentChannelId(NotifyEvent.URGENT))
        assertEquals("bageo_call_summaries", NotifyPolicy.currentChannelId(NotifyEvent.SUMMARY))
        assertEquals(4, NotifyPolicy.currentImportance(NotifyEvent.AI_LIVE))
        assertEquals(4, NotifyPolicy.currentImportance(NotifyEvent.IMPORTANT_CALL))
        assertEquals(3, NotifyPolicy.currentImportance(NotifyEvent.SUMMARY))
    }

    @Test
    fun owner_note_is_cleaned_and_cut_on_a_grapheme() {
        val json = LiveFrames.ownerNoteJson("lc_1", "a1b2c3d4", "  我今天在家\n", 1735000012000L)
        assertEquals(
            "{\"type\":\"owner_note\",\"v\":1,\"call\":\"lc_1\",\"nid\":\"a1b2c3d4\",\"text\":\"我今天在家\",\"at\":1735000012000}",
            json,
        )
        assertNull(LiveFrames.ownerNoteJson("lc_1", "n", " \n\u202A ", 1L))
        val marked = LiveFrames.sanitizeOwnerNote("hi\u202Ethere")
        assertEquals("hithere", marked)
        val long = "e\u0301" + "a".repeat(200)
        val cut = LiveFrames.sanitizeOwnerNote(long)
        assertNotNull(cut)
        assertTrue(cut!!.startsWith("e\u0301"))
        assertTrue(cut.length < long.length)
        // 199 letters plus one grapheme (e + combining acute) is exactly 200. A code-point cut would drop the mark.
        val kept = LiveFrames.sanitizeOwnerNote("a".repeat(199) + "e\u0301")
        assertEquals("a".repeat(199) + "e\u0301", kept)
    }

    @Test
    fun other_event_kinds_parse() {
        val snapshot = """
            {"type":"live_event","v":1,"call":"lc_9","seq":1,"t":"snapshot","open":{"record_id":"r","started_at":"2026-12-12T10:00:00Z","mode":"callback","caller":{"number":"+1-555-0100","name":"","region":"us","kind":"unknown"},"lang":"en","dir":"ltr","ui":{}},"lines":[{"id":"l1","who":"carrier","text":"...","final":true}],"verdict":null,"speaking":false}
        """.trim()
        val (got, cursor) = LiveFrames.ingest(snapshot, SeqCursor())
        val event = (got as Ingest.Event).event as LiveEvent.Snapshot
        assertEquals("callback", event.open?.mode)
        assertEquals(Who.CARRIER, event.lines.single().who)
        assertFalse(event.speaking)
        val ack = """{"type":"live_event","v":1,"call":"lc_9","seq":2,"t":"owner_note_ack","nid":"n1","status":"queued","why":""}"""
        val (acked, _) = LiveFrames.ingest(ack, cursor)
        assertEquals("queued", ((acked as Ingest.Event).event as LiveEvent.OwnerNoteAck).status)
        val labels = """{"type":"ui_labels","v":1,"lang":"ar","dir":"rtl","labels":{"btn_reject":"رفض"}}"""
        val (ui, _) = LiveFrames.ingest(labels, SeqCursor())
        assertEquals("rtl", (ui as Ingest.Labels).labels.dir)
    }

    private fun goldenLines(): List<String> {
        val file = File("../../crates/agent/tests/live_events.golden.jsonl")
        assertTrue("golden file missing from ${File(".").absolutePath}", file.isFile)
        return file.readLines().filter { it.isNotBlank() }
    }
}
