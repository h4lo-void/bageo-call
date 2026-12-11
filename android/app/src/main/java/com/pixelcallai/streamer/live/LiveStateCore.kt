// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import java.time.OffsetDateTime

/**
 * What the hub may ask of the phone. The service implements it; tests use a fake.
 * Each call returns false when nothing was done (no such call, no connection).
 */
internal interface LiveHubHost {
    fun reject(instanceId: Long): Boolean
    fun aiNow(): Boolean
    fun answer(instanceId: Long): Boolean
    fun hangup(instanceId: Long): Boolean
    fun takeOver(): Boolean
    fun sendControl(json: String): Boolean
    fun telecomHasCall(): Boolean
    fun ringingInstance(): Long
}

/**
 * The hub's state machine with no Android classes, so the unit tests run it on the JVM.
 * Not thread-safe: [LiveCallHub] holds one lock around every call.
 */
internal class LiveHubCore(private val clock: () -> Long) {
    var state: LiveState? = null
        private set

    /** Labels from the last `ui_labels`; a call's own `ui` wins over these. */
    var uiLabels: UiLabels? = null
        private set

    /** Ring time when the ring preview is on (ms), null when it is off. Set before each [ingest]. */
    var ringPreviewMs: Long? = null

    /** The state on screen came from the replay file, not from a call: no Telecom guard, actions are simulated. */
    var replay: Boolean = false
        private set

    private var cursor = SeqCursor()
    private var pendingRing: LiveState? = null
    private var endedAtMs = 0L
    private var noCallSinceMs = 0L
    private var replayNoteSeq = 0

    /** True when [state] changed. */
    fun ingest(text: String, fromReplay: Boolean = false, ringInstance: Long = 0L): Boolean {
        val (got, next) = LiveFrames.ingest(text, cursor)
        cursor = prune(next)
        return when (got) {
            is Ingest.Labels -> {
                uiLabels = got.labels
                val s = state ?: return true
                state = s.copy(labels = got.labels.labels + s.labels)
                true
            }
            Ingest.Ignored -> false
            is Ingest.Event -> apply(got.event, text, fromReplay, ringInstance)
        }
    }

    private fun apply(event: LiveEvent, raw: String, fromReplay: Boolean, ringInstance: Long): Boolean {
        val now = clock()
        val cur = state
        if (!LiveFrames.keepForCurrent(event.t, event.call, cur?.call)) return false
        return when (event) {
            is LiveEvent.Ring -> {
                val fresh = ringState(event, now, ringInstance)
                if (cur == null || cur.phase == LivePhase.ENDED || ringExpired(cur, now) || cur.call == event.call) {
                    replace(fresh, fromReplay)
                } else {
                    pendingRing = fresh
                    false
                }
            }
            is LiveEvent.Open -> {
                val base = when {
                    cur?.call == event.call -> cur
                    pendingRing?.call == event.call -> pendingRing.also { pendingRing = null }
                    else -> null
                }
                val opened = openState(base, event.call, event.body, now)
                if (base != null && base === cur) {
                    state = opened
                    noCallSinceMs = 0L
                    true
                } else {
                    replace(opened, fromReplay)
                }
            }
            is LiveEvent.Snapshot -> {
                val body = event.open
                val base = if (cur?.call == event.call) cur else null
                val opened = if (body != null) openState(base, event.call, body, now) else base ?: return false
                val nids = rawLineNids(raw)
                val lines = event.lines.mapIndexed { i, w ->
                    val old = base?.lines?.firstOrNull { it.id == w.id }
                    lineOf(w, nids.getOrNull(i), old)
                }.takeLast(MAX_LINES)
                val next = opened.copy(
                    lines = lines,
                    verdict = event.verdict?.let { verdictOf(it) } ?: opened.verdict,
                    aiSpeaking = event.speaking,
                    phase = if (opened.phase == LivePhase.RINGING) LivePhase.AI_ANSWERING else opened.phase,
                )
                if (base != null) {
                    state = next
                    true
                } else {
                    replace(next, fromReplay)
                }
            }
            is LiveEvent.RingUpdate -> {
                val s = cur ?: return false
                state = s.copy(last = event.last)
                true
            }
            is LiveEvent.Line -> {
                val s = cur ?: return false
                val nid = if (event.line.who == Who.OWNER) rawNid(raw) else null
                state = s.copy(lines = upsertLine(s.lines, event.line, nid))
                true
            }
            is LiveEvent.Verdict -> {
                val s = cur ?: return false
                state = s.copy(verdict = verdictOf(event.verdict))
                true
            }
            is LiveEvent.Speak -> {
                val s = cur ?: return false
                if (event.who != Who.AI) return false
                state = s.copy(aiSpeaking = event.on)
                true
            }
            is LiveEvent.State -> {
                val s = cur ?: return false
                when (event.state) {
                    "owner_took_over" -> {
                        state = s.copy(phase = LivePhase.OWNER_TOOK_OVER, aiSpeaking = false)
                        true
                    }
                    else -> false
                }
            }
            is LiveEvent.RingCancel -> end(now)
            is LiveEvent.End -> {
                val s = cur ?: return false
                if (event.recordId.isNotEmpty() && s.recordId == null) state = s.copy(recordId = event.recordId)
                end(now)
            }
            is LiveEvent.OwnerNoteAck -> {
                val s = cur ?: return false
                val status = when (event.status) {
                    "queued" -> NoteStatus.QUEUED
                    "sent" -> NoteStatus.SENT
                    "dropped" -> NoteStatus.DROPPED
                    else -> return false
                }
                val notice = if (status == NoteStatus.DROPPED) NOTICE_DROPPED else s.noteNotice
                state = s.copy(notes = upsertNote(s.notes, NoteState(event.nid, status, event.why)), noteNotice = notice)
                true
            }
        }
    }

    /** Ring and active-call guards. Call about once a second. */
    fun tick(telecomHasCall: Boolean): Boolean {
        val now = clock()
        val s = state ?: return false
        when (s.phase) {
            LivePhase.RINGING -> if (ringExpired(s, now)) return end(now)
            LivePhase.AI_ANSWERING, LivePhase.OWNER_TOOK_OVER -> {
                if (replay || telecomHasCall) {
                    noCallSinceMs = 0L
                } else if (noCallSinceMs == 0L) {
                    noCallSinceMs = now
                } else if (now - noCallSinceMs > NO_CALL_GRACE_MS) {
                    return end(now)
                }
            }
            LivePhase.ENDED -> if (now - endedAtMs > ENDED_KEEP_MS) {
                state = null
                replay = false
                return true
            }
        }
        return false
    }

    /** The owner acted on the ring (declined it or took it): the preview closes now, not when the agent says so. */
    fun localEnd(): Boolean = end(clock())

    fun localTakeOver(): Boolean {
        val s = state ?: return false
        if (s.phase != LivePhase.AI_ANSWERING) return false
        state = s.copy(phase = LivePhase.OWNER_TOOK_OVER, aiSpeaking = false)
        return true
    }

    fun noteSending(nid: String): Boolean {
        val s = state ?: return false
        state = s.copy(notes = upsertNote(s.notes, NoteState(nid, NoteStatus.SENDING, null)), noteNotice = null)
        return true
    }

    fun noteFailed(nid: String): Boolean {
        val s = state ?: return false
        state = s.copy(
            notes = upsertNote(s.notes, NoteState(nid, NoteStatus.FAILED, WHY_SEND_FAILED)),
            noteNotice = NOTICE_SEND_FAILED,
        )
        return true
    }

    /** Replay only: what the agent would answer to a note, so the screens can be checked without a call. */
    fun replayEcho(nid: String, text: String): Boolean {
        val s = state ?: return false
        replayNoteSeq++
        val line = LiveLine("rn$replayNoteSeq", Who.OWNER, text, final = true, lang = null, tr = null, nid = nid)
        state = s.copy(
            lines = (s.lines + line).takeLast(MAX_LINES),
            notes = upsertNote(s.notes, NoteState(nid, NoteStatus.SENT, null)),
            noteNotice = null,
        )
        return true
    }

    fun setTranslateDismissed(dismissed: Boolean): Boolean {
        val s = state ?: return false
        if (s.translateDismissed == dismissed) return false
        state = s.copy(translateDismissed = dismissed)
        return true
    }

    /**
     * Translations for call [call]: (line id, the text that was translated, translation). A line
     * whose text changed since is left alone. The first translation turns translating on for the call.
     */
    fun applyTranslations(call: String, got: List<Triple<String, String, String>>): Boolean {
        val s = state ?: return false
        if (s.call != call || got.isEmpty()) return false
        var hit = false
        val lines = s.lines.map { line ->
            val t = got.firstOrNull { it.first == line.id && it.second == line.text && it.third.isNotBlank() }
            if (t != null && line.tr != t.third) {
                hit = true
                line.copy(tr = t.third)
            } else {
                line
            }
        }
        if (!hit) return false
        state = s.copy(lines = lines, translateActive = true)
        return true
    }

    private fun end(now: Long): Boolean {
        val s = state ?: return false
        if (s.phase == LivePhase.ENDED) return false
        endedAtMs = now
        noCallSinceMs = 0L
        val notes = s.notes.map {
            if (it.status == NoteStatus.SENDING || it.status == NoteStatus.QUEUED) NoteState(it.nid, NoteStatus.DROPPED, WHY_ENDED) else it
        }
        state = s.copy(phase = LivePhase.ENDED, aiSpeaking = false, notes = notes)
        val next = pendingRing
        pendingRing = null
        if (next != null && !ringExpired(next, now)) state = next
        return true
    }

    private fun replace(next: LiveState, fromReplay: Boolean): Boolean {
        state = next
        replay = fromReplay
        noCallSinceMs = 0L
        endedAtMs = 0L
        if (pendingRing?.call == next.call) pendingRing = null
        return true
    }

    private fun ringExpired(s: LiveState, now: Long): Boolean =
        s.phase == LivePhase.RINGING && now > s.ringEndsAtMs + RING_GRACE_MS

    private fun ringState(r: LiveEvent.Ring, now: Long, ringInstance: Long): LiveState {
        val ringMs = ringPreviewMs ?: r.aiAfterMs
        return LiveState(
            call = r.call,
            recordId = null,
            instanceId = ringInstance,
            phase = LivePhase.RINGING,
            mode = "incoming",
            callerNumber = r.caller.number,
            callerName = r.caller.name,
            region = r.caller.region,
            kind = r.caller.kind,
            last = r.last,
            lines = emptyList(),
            verdict = null,
            aiSpeaking = false,
            startedAtMs = now,
            ringEndsAtMs = now + ringMs.coerceAtLeast(0L),
            ownerLang = langOr(r.lang),
            rtl = r.dir == "rtl",
            labels = (uiLabels?.labels ?: emptyMap()) + r.ui,
            translateActive = false,
            translateDismissed = false,
            notes = emptyList(),
            noteNotice = null,
        )
    }

    private fun openState(base: LiveState?, call: String, o: WireOpen, now: Long): LiveState {
        val started = parseIso(o.startedAt) ?: now
        val labels = (base?.labels ?: uiLabels?.labels ?: emptyMap()) + o.ui
        val lang = o.lang.ifBlank { base?.ownerLang.orEmpty() }
        if (base != null) {
            return base.copy(
                recordId = o.recordId.ifBlank { base.recordId.orEmpty() }.ifBlank { null },
                phase = if (base.phase == LivePhase.RINGING) LivePhase.AI_ANSWERING else base.phase,
                mode = o.mode.ifBlank { base.mode },
                callerNumber = o.caller.number.ifBlank { base.callerNumber },
                callerName = o.caller.name.ifBlank { base.callerName },
                region = o.caller.region ?: base.region,
                kind = o.caller.kind ?: base.kind,
                startedAtMs = started,
                ownerLang = langOr(lang),
                rtl = if (o.dir.isNotBlank()) o.dir == "rtl" else base.rtl,
                labels = labels,
            )
        }
        return LiveState(
            call = call,
            recordId = o.recordId.ifBlank { null },
            instanceId = 0L,
            phase = LivePhase.AI_ANSWERING,
            mode = o.mode.ifBlank { "incoming" },
            callerNumber = o.caller.number,
            callerName = o.caller.name,
            region = o.caller.region,
            kind = o.caller.kind,
            last = null,
            lines = emptyList(),
            verdict = null,
            aiSpeaking = false,
            startedAtMs = started,
            ringEndsAtMs = started,
            ownerLang = langOr(lang),
            rtl = o.dir == "rtl",
            labels = labels,
            translateActive = false,
            translateDismissed = false,
            notes = emptyList(),
            noteNotice = null,
        )
    }

    private fun langOr(lang: String): String = lang.ifBlank { uiLabels?.lang.orEmpty() }.ifBlank { "en" }

    /** Remembers the last few calls only; an older call's frames are dropped by [LiveFrames.keepForCurrent] anyway. */
    private fun prune(c: SeqCursor): SeqCursor {
        if (c.lastByCall.size <= MAX_CALLS_KEPT) return c
        val keep = c.lastByCall.entries.toList().takeLast(MAX_CALLS_KEPT)
        return SeqCursor(keep.associate { it.key to it.value })
    }

    companion object {
        const val MAX_LINES = 80
        const val RING_GRACE_MS = 15_000L
        const val NO_CALL_GRACE_MS = 3_000L
        const val ENDED_KEEP_MS = 10_000L
        const val MAX_CALLS_KEPT = 16
        const val NOTICE_SEND_FAILED = "note_send_failed"
        const val NOTICE_DROPPED = "note_dropped_other"
        const val WHY_SEND_FAILED = "send_failed"
        const val WHY_ENDED = "ended"

        fun verdictOf(v: WireVerdict): LiveVerdict = LiveVerdict(
            kind = v.kind,
            scenario = v.scenario,
            headline = v.headline,
            advice = v.advice,
            confidence = v.confidence,
            urgent = v.urgent,
            released = v.released,
        )

        fun lineOf(w: WireLine, nid: String?, old: LiveLine?): LiveLine = LiveLine(
            id = w.id,
            who = w.who,
            text = w.text,
            final = w.final,
            lang = w.lang ?: old?.lang,
            tr = old?.tr?.takeIf { old.text == w.text },
            nid = nid ?: old?.nid,
        )

        /** A new version of a line replaces the one with the same id; a changed text drops its old translation. */
        fun upsertLine(lines: List<LiveLine>, w: WireLine, nid: String?): List<LiveLine> {
            val i = lines.indexOfFirst { it.id == w.id }
            if (i < 0) return (lines + lineOf(w, nid, null)).takeLast(MAX_LINES)
            val out = lines.toMutableList()
            out[i] = lineOf(w, nid, lines[i])
            return out
        }

        fun upsertNote(notes: List<NoteState>, n: NoteState): List<NoteState> {
            val i = notes.indexOfFirst { it.nid == n.nid }
            if (i < 0) return (notes + n).takeLast(MAX_LINES)
            val out = notes.toMutableList()
            // An ack that comes after "sent" (a late "queued") does not move the note back.
            if (out[i].status == NoteStatus.SENT && n.status == NoteStatus.QUEUED) return notes
            out[i] = n
            return out
        }

        /** `nid` of an owner line (A-1 sends it beside the line; the contract's wire line has no field for it). */
        fun rawNid(raw: String): String? {
            val root = LiveJson.parse(raw) as? LiveJson.Obj ?: return null
            return (root.map["nid"] as? LiveJson.Str)?.value?.takeIf { it.isNotEmpty() }
        }

        /** Same, for each entry of a snapshot's `lines`, by position (null where none). */
        fun rawLineNids(raw: String): List<String?> {
            val root = LiveJson.parse(raw) as? LiveJson.Obj ?: return emptyList()
            val arr = root.map["lines"] as? LiveJson.Arr ?: return emptyList()
            // Same entries the contract keeps (a line with an unknown `who` is skipped there too).
            val out = mutableListOf<String?>()
            for (item in arr.items) {
                val o = item as? LiveJson.Obj ?: continue
                val who = (o.map["who"] as? LiveJson.Str)?.value.orEmpty()
                if (LiveFrames.whoOf(who) == null) continue
                out += (o.map["nid"] as? LiveJson.Str)?.value?.takeIf { it.isNotEmpty() }
            }
            return out
        }

        fun parseIso(text: String): Long? = try {
            if (text.isBlank()) null else OffsetDateTime.parse(text).toInstant().toEpochMilli()
        } catch (_: Exception) {
            null
        }
    }
}

/**
 * The hub's actions on top of [LiveHubCore] and a [LiveHubHost], still with no Android classes.
 * Returns whether the action was taken.
 */
internal class LiveHubEngine(val core: LiveHubCore, var host: LiveHubHost, private val clock: () -> Long, private val newNid: () -> String) {
    fun act(a: LiveAction): Boolean {
        val s = core.state ?: return false
        return when (a) {
            LiveAction.Reject -> {
                if (s.phase != LivePhase.RINGING) return false
                if (core.replay || host.reject(s.instanceId)) core.localEnd() else false
            }
            LiveAction.AiNow -> {
                if (s.phase != LivePhase.RINGING) return false
                core.replay || host.aiNow()
            }
            LiveAction.Answer -> {
                if (s.phase != LivePhase.RINGING) return false
                if (core.replay || host.answer(s.instanceId)) core.localEnd() else false
            }
            LiveAction.Hangup -> {
                if (s.phase == LivePhase.ENDED) return false
                if (core.replay) core.localEnd() else host.hangup(s.instanceId)
            }
            LiveAction.TakeOver -> {
                if (s.phase != LivePhase.AI_ANSWERING) return false
                if (core.replay || host.takeOver()) core.localTakeOver() else false
            }
            LiveAction.Minimize -> s.phase != LivePhase.ENDED
            is LiveAction.SendNote -> sendNote(s, a.text)
            is LiveAction.SetTranslate -> {
                core.setTranslateDismissed(!a.on)
                true
            }
            LiveAction.DismissPromo -> true
        }
    }

    private fun sendNote(s: LiveState, text: String): Boolean {
        if (s.phase != LivePhase.AI_ANSWERING) return false
        val clean = LiveFrames.sanitizeOwnerNote(text) ?: return false
        val nid = newNid()
        val json = LiveFrames.ownerNoteJson(s.call, nid, clean, clock()) ?: return false
        core.noteSending(nid)
        if (core.replay) return core.replayEcho(nid, clean)
        if (host.sendControl(json)) return true
        core.noteFailed(nid)
        return false
    }
}
