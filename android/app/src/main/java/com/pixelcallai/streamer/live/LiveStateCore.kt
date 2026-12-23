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

    /** Ring time with the ring preview on (ms), from Bageo's own; null when it is off. Set before each [ingest]. */
    var previewRing: ((Long) -> Long)? = null

    /** The state on screen came from the replay file, not from a call: no Telecom guard, actions are simulated. */
    var replay: Boolean = false
        private set

    private var cursor = SeqCursor()

    /** Calls that came while another was still on screen, oldest first; each waits for the one before to end. */
    private val queued = ArrayList<Queued>()

    /**
     * The ring the owner declined or picked up a moment ago, kept until the phone says whether
     * it worked; [closedNotice] is what the ring says if it comes back.
     */
    private var rejected: LiveState? = null
    private var closedNotice = NOTICE_REJECT_FAILED
    private var endedAtMs = 0L
    private var noCallSinceMs = 0L
    private var replayNoteSeq = 0

    private class Queued(val state: LiveState, val replay: Boolean)

    /** Call ids waiting behind the call on screen, oldest first. */
    fun queuedCalls(): List<String> = queued.map { it.state.call }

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

    /**
     * Each event goes to its own call: the call on screen, a call waiting behind it, or (ring,
     * open, snapshot only) a new call. A new call takes the screen only when the call on screen
     * has ended or its ring ran out; otherwise it waits. A waiting call's `ring_cancel` or `end`
     * takes it off the queue, so a call that hung up while waiting is never shown.
     */
    private fun apply(event: LiveEvent, raw: String, fromReplay: Boolean, ringInstance: Long): Boolean {
        val now = clock()
        val cur = state
        if (cur != null && cur.call == event.call) return applyCurrent(cur, event, raw, fromReplay, ringInstance, now)
        val qi = queued.indexOfFirst { it.state.call == event.call }
        if (qi >= 0) {
            val q = queued[qi]
            if (event is LiveEvent.RingCancel || event is LiveEvent.End) {
                queued.removeAt(qi)
            } else {
                val next = step(q.state, event, raw, now, ringInstance, q.replay)
                if (next != null) queued[qi] = Queued(next, q.replay)
            }
            return false
        }
        if (!LiveFrames.keepForCurrent(event.t, event.call, cur?.call)) return false
        val fresh = step(null, event, raw, now, ringInstance, fromReplay) ?: return false
        if (cur == null || !stillOn(cur, now)) return replace(fresh, fromReplay)
        queued.add(Queued(fresh, fromReplay))
        while (queued.size > MAX_QUEUED) queued.removeAt(0)
        return false
    }

    private fun applyCurrent(cur: LiveState, event: LiveEvent, raw: String, fromReplay: Boolean, ringInstance: Long, now: Long): Boolean =
        when (event) {
            // The same call ringing again starts over.
            is LiveEvent.Ring -> replace(ringState(event, now, ringInstance), fromReplay)
            is LiveEvent.RingCancel -> end(now)
            is LiveEvent.End -> {
                if (event.recordId.isNotEmpty() && cur.recordId == null) state = cur.copy(recordId = event.recordId)
                end(now)
            }
            else -> {
                val next = step(cur, event, raw, now, ringInstance, replay)
                if (next == null) {
                    false
                } else {
                    if (event is LiveEvent.Open) noCallSinceMs = 0L
                    state = next
                    true
                }
            }
        }

    /**
     * Call [s] (null: not seen yet) after [event]; null when the event changes nothing.
     * `ring_cancel` and `end` are handled by the caller.
     */
    private fun step(s: LiveState?, event: LiveEvent, raw: String, now: Long, ringInstance: Long, replayed: Boolean): LiveState? =
        when (event) {
            is LiveEvent.Ring -> ringState(event, now, ringInstance)
            is LiveEvent.Open -> openState(s, event.call, event.body, now, replayed)
            is LiveEvent.Snapshot -> {
                val body = event.open
                val opened = if (body != null) openState(s, event.call, body, now, replayed) else s
                if (opened == null) {
                    null
                } else {
                    val nids = rawLineNids(raw)
                    val before = s?.lines?.associateBy { it.id }.orEmpty()
                    val fromSnapshot = event.lines.mapIndexed { i, w ->
                        val old = before[w.id]
                        lineOf(w, nids.getOrNull(i), old)
                    }
                    val kept = if (s != null && s.call == event.call) earlierLines(s.lines, fromSnapshot) else emptyList()
                    val lines = (kept + fromSnapshot).takeLast(MAX_LINES)
                    opened.copy(
                        lines = lines,
                        verdict = event.verdict?.let { verdictOf(it) } ?: opened.verdict,
                        aiSpeaking = event.speaking,
                        phase = if (opened.phase == LivePhase.RINGING) LivePhase.AI_ANSWERING else opened.phase,
                    )
                }
            }
            is LiveEvent.RingUpdate -> s?.copy(last = event.last)
            is LiveEvent.Line -> s?.let {
                val nid = if (event.line.who == Who.OWNER) rawNid(raw) else null
                it.copy(lines = upsertLine(it.lines, event.line, nid))
            }
            is LiveEvent.Verdict -> s?.copy(verdict = verdictOf(event.verdict))
            is LiveEvent.Speak -> if (event.who == Who.AI) s?.copy(aiSpeaking = event.on) else null
            is LiveEvent.State -> when (event.state) {
                "owner_took_over" -> s?.copy(phase = LivePhase.OWNER_TOOK_OVER, aiSpeaking = false)
                else -> null
            }
            is LiveEvent.OwnerNoteAck -> {
                val status = when (event.status) {
                    "queued" -> NoteStatus.QUEUED
                    "sent" -> NoteStatus.SENT
                    "dropped" -> NoteStatus.DROPPED
                    else -> null
                }
                if (s == null || status == null) {
                    null
                } else {
                    val notice = if (status == NoteStatus.DROPPED) NOTICE_DROPPED else s.noteNotice
                    s.copy(notes = upsertNote(s.notes, NoteState(event.nid, status, event.why)), noteNotice = notice)
                }
            }
            is LiveEvent.RingCancel, is LiveEvent.End -> null
        }

    /** [s] is still a call the owner should see: not ended, and not a ring that ran out. */
    private fun stillOn(s: LiveState, now: Long): Boolean = s.phase != LivePhase.ENDED && !ringExpired(s, now)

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
                rejected = null
                return true
            }
        }
        return false
    }

    /** The owner acted on the ring (declined it or took it): the preview closes now, not when the agent says so. */
    fun localEnd(): Boolean = end(clock())

    /** The owner's decline went out to the phone: the preview closes now; [undoReject] brings it back if it did not work. */
    fun localReject(): Boolean = closeForOwner(NOTICE_REJECT_FAILED)

    /** The owner's pick-up went out to the phone: the preview closes now; [undoAnswer] brings it back if it did not work. */
    fun localAnswer(): Boolean = closeForOwner(NOTICE_ANSWER_FAILED)

    private fun closeForOwner(notice: String): Boolean {
        val s = state ?: return false
        if (!end(clock())) return false
        rejected = s
        closedNotice = notice
        return true
    }

    /** A one-line notice for the owner on the call on screen ([LiveState.noteNotice]). */
    fun notice(key: String): Boolean {
        val s = state ?: return false
        if (s.noteNotice == key) return false
        state = s.copy(noteNotice = key)
        return true
    }

    /**
     * The phone could not decline the ring of call [instanceId] (0 = not known): it is back on
     * screen with [NOTICE_REJECT_FAILED] and goes on as before. A call that took the screen
     * meanwhile waits behind it again.
     */
    fun undoReject(instanceId: Long): Boolean = reopen(instanceId, NOTICE_REJECT_FAILED)

    /** Same for a pick-up the phone could not make: the ring is back with [NOTICE_ANSWER_FAILED]. */
    fun undoAnswer(instanceId: Long): Boolean = reopen(instanceId, NOTICE_ANSWER_FAILED)

    private fun reopen(instanceId: Long, notice: String): Boolean {
        val r = rejected ?: return false
        if (closedNotice != notice) return false
        rejected = null
        if (instanceId != 0L && r.instanceId != 0L && r.instanceId != instanceId) return false
        val cur = state
        if (cur != null && cur.call == r.call && cur.phase != LivePhase.ENDED) return false
        if (cur != null && cur.call != r.call && cur.phase != LivePhase.ENDED) {
            queued.add(0, Queued(cur, replay))
            while (queued.size > MAX_QUEUED) queued.removeAt(queued.size - 1)
        }
        // Only a real call is declined on the phone (a replayed one ends at once), so this is not a replay.
        state = r.copy(noteNotice = notice)
        replay = false
        endedAtMs = 0L
        noCallSinceMs = 0L
        return true
    }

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
        // The oldest waiting call still on takes the screen; a ring that ran out meanwhile is dropped.
        while (queued.isNotEmpty()) {
            val q = queued.removeAt(0)
            if (!stillOn(q.state, now)) continue
            replace(q.state, q.replay)
            break
        }
        return true
    }

    private fun replace(next: LiveState, fromReplay: Boolean): Boolean {
        state = next
        replay = fromReplay
        noCallSinceMs = 0L
        endedAtMs = 0L
        queued.removeAll { it.state.call == next.call }
        return true
    }

    private fun ringExpired(s: LiveState, now: Long): Boolean =
        s.phase == LivePhase.RINGING && now > s.ringEndsAtMs + RING_GRACE_MS

    private fun ringState(r: LiveEvent.Ring, now: Long, ringInstance: Long): LiveState {
        val ringMs = previewRing?.invoke(r.aiAfterMs) ?: r.aiAfterMs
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

    private fun openState(base: LiveState?, call: String, o: WireOpen, now: Long, replayed: Boolean): LiveState {
        // The timestamps in a recording belong to the original call. Start the replay
        // clock at pickup and keep it through subsequent snapshots.
        val started = if (replayed) {
            base?.takeUnless { it.phase == LivePhase.RINGING }?.startedAtMs ?: now
        } else {
            parseIso(o.startedAt)?.coerceAtMost(now) ?: now
        }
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
                // The ring's "could not decline / pick up" is over once the AI has the call.
                noteNotice = base.noteNotice.takeUnless { it == NOTICE_REJECT_FAILED || it == NOTICE_ANSWER_FAILED },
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

    /** Remembers the last few calls only (more than the screen and the queue hold); an older call's frames are dropped anyway. */
    private fun prune(c: SeqCursor): SeqCursor {
        if (c.lastByCall.size <= MAX_CALLS_KEPT) return c
        val keep = c.lastByCall.entries.toList().takeLast(MAX_CALLS_KEPT)
        return SeqCursor(keep.associate { it.key to it.value })
    }

    companion object {
        /** The whole call is kept: 2000 sentences of about 300 bytes are under 1 MB; only past that is the oldest dropped. */
        const val MAX_LINES = 2000
        const val MAX_NOTES = 80
        const val RING_GRACE_MS = 15_000L
        const val NO_CALL_GRACE_MS = 3_000L
        const val ENDED_KEEP_MS = 10_000L
        const val MAX_CALLS_KEPT = 16
        const val MAX_QUEUED = 4
        const val NOTICE_SEND_FAILED = "note_send_failed"
        const val NOTICE_DROPPED = "note_dropped_other"
        const val NOTICE_REJECT_FAILED = "reject_failed"
        const val NOTICE_ANSWER_FAILED = "answer_failed"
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

        /**
         * A reconnect snapshot of the same call carries only its last lines; the ones shown before
         * them stay. Kept: the finished lines before the first line the snapshot also has (all of
         * them when it shares none), minus any id the snapshot carries. An unfinished line from
         * before the gap would never be completed, so it goes.
         */
        fun earlierLines(shown: List<LiveLine>, snapshot: List<LiveLine>): List<LiveLine> {
            if (shown.isEmpty()) return emptyList()
            val ids = snapshot.mapTo(HashSet()) { it.id }
            val firstShared = shown.indexOfFirst { it.id in ids }
            val head = if (firstShared < 0) shown else shown.subList(0, firstShared)
            return head.filter { it.final && it.id !in ids }
        }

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
            if (i < 0) return (notes + n).takeLast(MAX_NOTES)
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
                if (core.replay) return core.localEnd()
                // Not declined (no service, the phone refused): the ring stays on screen and says so.
                if (host.reject(s.instanceId)) {
                    core.localReject()
                } else {
                    core.notice(LiveHubCore.NOTICE_REJECT_FAILED)
                    false
                }
            }
            LiveAction.AiNow -> {
                if (s.phase != LivePhase.RINGING) return false
                core.replay || host.aiNow()
            }
            LiveAction.Answer -> {
                if (s.phase != LivePhase.RINGING) return false
                if (core.replay) return core.localEnd()
                // Not picked up (no service, not this call, the phone refused): the ring stays on screen and says so.
                if (host.answer(s.instanceId)) {
                    core.localAnswer()
                } else {
                    core.notice(LiveHubCore.NOTICE_ANSWER_FAILED)
                    false
                }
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
            is LiveAction.SendNote -> sendNote(s, a.text, a.call)
            is LiveAction.SetTranslate -> {
                core.setTranslateDismissed(!a.on)
                true
            }
            LiveAction.DismissPromo -> true
        }
    }

    private fun sendNote(s: LiveState, text: String, draftCall: String?): Boolean {
        if (s.phase != LivePhase.AI_ANSWERING) return false
        if (draftCall != null && draftCall != s.call) return false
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
