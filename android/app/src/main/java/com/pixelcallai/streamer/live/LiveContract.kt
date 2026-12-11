// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import androidx.core.app.NotificationCompat
import com.pixelcallai.streamer.BuildConfig
import org.json.JSONObject
import java.text.BreakIterator

/**
 * Frozen wire types for the standalone live preview (batch 4, step 0-K).
 * Later blocks fill the shells. Ask before changing a signature here.
 *
 * Section 12 overrides the earlier default table: ring preview ships off,
 * preview seconds default to 6 (clamped 3..8), scam style is tray, and a
 * stall does not drop an owner note. Those defaults are data only; each
 * block applies them later. Existing channel ids and importance stay as they
 * are today until the notify-policy block replaces [NotifyPolicy].
 */

enum class Who { CALLER, AI, CARRIER, OWNER }

enum class NoteStatus { SENDING, QUEUED, SENT, DROPPED, FAILED }

enum class SurfaceKind { WEB, PREVIEW, FLOAT, NOTIFICATION }

enum class LivePhase { RINGING, AI_ANSWERING, OWNER_TOOK_OVER, ENDED }

enum class NotifyEvent {
    AI_LIVE,
    IMPORTANT_CALL,
    URGENT,
    SCAM,
    SUMMARY,
    ERRAND_RESULT,
    AI_QUESTION,
    REMINDER,
}

data class LastCall(val atIso: String, val text: String, val flag: String?)

data class NoteState(val nid: String, val status: NoteStatus, val why: String?)

data class Enhanced(val promoted: Boolean, val vendor: String?)

data class EventSetting(
    val on: Boolean,
    val style: String,
    val sound: Boolean,
    val vibrate: Boolean,
    val lock: String,
)

data class NotifySettings(
    val events: Map<NotifyEvent, EventSetting>,
    val liveTranslate: String,
    val ringPreviewOn: Boolean,
    val ringPreviewSecs: Int,
    val vendorIsland: String,
)

data class LiveLine(
    val id: String,
    val who: Who,
    val text: String,
    val final: Boolean,
    val lang: String?,
    val tr: String?,
    val nid: String? = null,
)

data class LiveVerdict(
    val kind: String,
    val scenario: String?,
    val headline: String,
    val advice: String?,
    val confidence: String,
    val urgent: Boolean,
    val released: Boolean,
)

data class LiveState(
    val call: String,
    val recordId: String?,
    val instanceId: Long,
    val phase: LivePhase,
    val mode: String,
    val callerNumber: String,
    val callerName: String,
    val region: String?,
    val kind: String?,
    val last: LastCall?,
    val lines: List<LiveLine>,
    val verdict: LiveVerdict?,
    val aiSpeaking: Boolean,
    val startedAtMs: Long,
    val ringEndsAtMs: Long,
    val ownerLang: String,
    val rtl: Boolean,
    val labels: Map<String, String>,
    val translateActive: Boolean,
    val translateDismissed: Boolean,
    val notes: List<NoteState>,
    val noteNotice: String?,
)

sealed interface LiveAction {
    data object Reject : LiveAction
    data object AiNow : LiveAction
    data object Answer : LiveAction
    data object Hangup : LiveAction
    data object TakeOver : LiveAction
    data object Minimize : LiveAction
    data class SendNote(val text: String) : LiveAction
    data class SetTranslate(val on: Boolean) : LiveAction
    data object DismissPromo : LiveAction
}

/** Wire `caller` object. Blank region or kind is null. */
data class WireCaller(
    val number: String,
    val name: String,
    val region: String?,
    val kind: String?,
)

data class WireOpen(
    val recordId: String,
    val startedAt: String,
    val mode: String,
    val caller: WireCaller,
    val lang: String,
    val dir: String,
    val ui: Map<String, String>,
)

data class WireLine(
    val id: String,
    val who: Who,
    val text: String,
    val final: Boolean,
    val lang: String?,
)

data class WireVerdict(
    val kind: String,
    val scenario: String?,
    val typology: String?,
    val confidence: String,
    val urgent: Boolean,
    val released: Boolean,
    val headline: String,
    val advice: String?,
)

sealed class LiveEvent {
    abstract val call: String
    abstract val seq: Int
    abstract val t: String

    data class Ring(
        override val call: String,
        override val seq: Int,
        val caller: WireCaller,
        val last: LastCall?,
        val aiAfterMs: Long,
        val lang: String,
        val dir: String,
        val ui: Map<String, String>,
    ) : LiveEvent() {
        override val t: String = "ring"
    }

    data class RingUpdate(
        override val call: String,
        override val seq: Int,
        val last: LastCall?,
    ) : LiveEvent() {
        override val t: String = "ring_update"
    }

    data class Open(
        override val call: String,
        override val seq: Int,
        val body: WireOpen,
    ) : LiveEvent() {
        override val t: String = "open"
    }

    data class Line(
        override val call: String,
        override val seq: Int,
        val line: WireLine,
    ) : LiveEvent() {
        override val t: String = "line"
    }

    data class Verdict(
        override val call: String,
        override val seq: Int,
        val verdict: WireVerdict,
    ) : LiveEvent() {
        override val t: String = "verdict"
    }

    data class Speak(
        override val call: String,
        override val seq: Int,
        val who: Who,
        val on: Boolean,
    ) : LiveEvent() {
        override val t: String = "speak"
    }

    data class State(
        override val call: String,
        override val seq: Int,
        val state: String,
    ) : LiveEvent() {
        override val t: String = "state"
    }

    data class RingCancel(
        override val call: String,
        override val seq: Int,
        val reason: String,
    ) : LiveEvent() {
        override val t: String = "ring_cancel"
    }

    data class End(
        override val call: String,
        override val seq: Int,
        val recordId: String,
        val reason: String,
        val durationMs: Long,
    ) : LiveEvent() {
        override val t: String = "end"
    }

    data class Snapshot(
        override val call: String,
        override val seq: Int,
        val open: WireOpen?,
        val lines: List<WireLine>,
        val verdict: WireVerdict?,
        val speaking: Boolean,
    ) : LiveEvent() {
        override val t: String = "snapshot"
    }

    data class OwnerNoteAck(
        override val call: String,
        override val seq: Int,
        val nid: String,
        val status: String,
        val why: String?,
    ) : LiveEvent() {
        override val t: String = "owner_note_ack"
    }
}

data class UiLabels(val lang: String, val dir: String, val labels: Map<String, String>)

/** Last accepted `seq` per call. A repeated or older seq is dropped. */
data class SeqCursor(val lastByCall: Map<String, Int> = emptyMap())

sealed class Ingest {
    data class Event(val event: LiveEvent) : Ingest()
    data class Labels(val labels: UiLabels) : Ingest()
    data object Ignored : Ingest()
}

/**
 * JSON parse and assemble for live frames. No Android JSON stub: unit tests
 * run this on the JVM. Unknown `v` and a `seq` that is not newer are ignored,
 * not thrown.
 */
object LiveFrames {
    const val VERSION = 1
    const val OWNER_NOTE_MAX_GRAPHEMES = 200

    /** Section 12: stall does not drop the note. Later blocks must not re-add that drop. */
    const val OWNER_NOTE_BLOCKED_DURING_STALL = false

    const val RING_PREVIEW_SECS_MIN = 3
    const val RING_PREVIEW_SECS_MAX = 8
    const val RING_PREVIEW_SECS_DEFAULT = 6

    /** Only these may replace the call the hub is showing. */
    fun mayOpenCall(t: String): Boolean = t == "ring" || t == "open" || t == "snapshot"

    /**
     * A late `end` (or any other event) from the previous call must not close
     * the call on screen. [currentCall] null means nothing is on screen yet.
     */
    fun keepForCurrent(t: String, eventCall: String, currentCall: String?): Boolean {
        if (mayOpenCall(t)) return true
        return currentCall != null && eventCall == currentCall
    }

    fun clampRingPreviewSecs(secs: Int): Int = secs.coerceIn(RING_PREVIEW_SECS_MIN, RING_PREVIEW_SECS_MAX)

    /** Parse then write. Null when the text is not one JSON value. */
    fun canonical(text: String): String? = LiveJson.parse(text)?.let { LiveJson.write(it) }

    fun ingest(text: String, cursor: SeqCursor): Pair<Ingest, SeqCursor> {
        val root = LiveJson.parse(text) as? LiveJson.Obj ?: return Ingest.Ignored to cursor
        if (versionOf(root) != VERSION) return Ingest.Ignored to cursor
        when (str(root, "type")) {
            "ui_labels" -> {
                val labels = UiLabels(
                    lang = str(root, "lang").orEmpty(),
                    dir = str(root, "dir").orEmpty().ifBlank { "ltr" },
                    labels = stringMap(root, "labels"),
                )
                return Ingest.Labels(labels) to cursor
            }
            "live_event" -> Unit
            else -> return Ingest.Ignored to cursor
        }
        val call = str(root, "call") ?: return Ingest.Ignored to cursor
        val seq = intOf(root, "seq") ?: return Ingest.Ignored to cursor
        val last = cursor.lastByCall[call] ?: 0
        if (seq <= last) return Ingest.Ignored to cursor
        val event = readEvent(root, call, seq) ?: return Ingest.Ignored to cursor
        return Ingest.Event(event) to SeqCursor(cursor.lastByCall + (call to seq))
    }

    /**
     * The one place that builds `owner_note`. Empty after cleaning is not sent.
     * Newlines become spaces; control and bidi marks are removed; cut on
     * grapheme boundaries, never in the middle of a combining sequence.
     */
    fun ownerNoteJson(call: String, nid: String, text: String, at: Long): String? {
        val clean = sanitizeOwnerNote(text) ?: return null
        val obj = LiveJson.Obj(
            linkedMapOf(
                "type" to LiveJson.Str("owner_note"),
                "v" to LiveJson.Num("1"),
                "call" to LiveJson.Str(call),
                "nid" to LiveJson.Str(nid),
                "text" to LiveJson.Str(clean),
                "at" to LiveJson.Num(at.toString()),
            ),
        )
        return LiveJson.write(obj)
    }

    fun sanitizeOwnerNote(raw: String): String? {
        val spaced = buildString(raw.length) {
            for (ch in raw) {
                when (ch) {
                    '\n', '\r', '\u000B', '\u000C', '\u0085', '\u2028', '\u2029' -> append(' ')
                    else -> append(ch)
                }
            }
        }
        val stripped = buildString(spaced.length) {
            for (ch in spaced) {
                if (ch in '\u202A'..'\u202E' || ch in '\u2066'..'\u2069') continue
                if (ch.code < 0x20 || ch == '\u007F') continue
                append(ch)
            }
        }.trim()
        if (stripped.isEmpty()) return null
        return takeGraphemes(stripped, OWNER_NOTE_MAX_GRAPHEMES)
    }

    fun whoOf(name: String): Who? = when (name) {
        "caller" -> Who.CALLER
        "ai" -> Who.AI
        "carrier" -> Who.CARRIER
        "owner" -> Who.OWNER
        else -> null
    }

    fun whoName(who: Who): String = when (who) {
        Who.CALLER -> "caller"
        Who.AI -> "ai"
        Who.CARRIER -> "carrier"
        Who.OWNER -> "owner"
    }

    private fun readEvent(root: LiveJson.Obj, call: String, seq: Int): LiveEvent? {
        return when (str(root, "t")) {
            "ring" -> LiveEvent.Ring(
                call, seq, callerOf(root), lastOf(root), longOf(root, "ai_after_ms") ?: 0L,
                str(root, "lang").orEmpty(), str(root, "dir").orEmpty().ifBlank { "ltr" }, stringMap(root, "ui"),
            )
            "ring_update" -> LiveEvent.RingUpdate(call, seq, lastOf(root))
            "open" -> LiveEvent.Open(call, seq, openOf(root))
            "line" -> lineOf(root)?.let { LiveEvent.Line(call, seq, it) }
            "verdict" -> LiveEvent.Verdict(call, seq, verdictOf(root))
            "speak" -> LiveEvent.Speak(call, seq, whoOf(str(root, "who").orEmpty()) ?: Who.AI, boolOf(root, "on"))
            "state" -> LiveEvent.State(call, seq, str(root, "state").orEmpty())
            "ring_cancel" -> LiveEvent.RingCancel(call, seq, str(root, "reason").orEmpty())
            "end" -> LiveEvent.End(
                call, seq, str(root, "record_id").orEmpty(), str(root, "reason").orEmpty(),
                longOf(root, "duration_ms") ?: 0L,
            )
            "snapshot" -> LiveEvent.Snapshot(
                call, seq,
                (root.map["open"] as? LiveJson.Obj)?.let { openOf(it) },
                linesOf(root),
                (root.map["verdict"] as? LiveJson.Obj)?.let { verdictOf(it) },
                boolOf(root, "speaking"),
            )
            "owner_note_ack" -> LiveEvent.OwnerNoteAck(
                call, seq, str(root, "nid").orEmpty(), str(root, "status").orEmpty(),
                str(root, "why")?.takeIf { it.isNotEmpty() },
            )
            else -> null
        }
    }

    private fun openOf(root: LiveJson.Obj): WireOpen = WireOpen(
        recordId = str(root, "record_id").orEmpty(),
        startedAt = str(root, "started_at").orEmpty(),
        mode = str(root, "mode").orEmpty(),
        caller = callerOf(root),
        lang = str(root, "lang").orEmpty(),
        dir = str(root, "dir").orEmpty().ifBlank { "ltr" },
        ui = stringMap(root, "ui"),
    )

    private fun callerOf(root: LiveJson.Obj): WireCaller {
        val o = root.map["caller"] as? LiveJson.Obj
        return WireCaller(
            number = o?.let { str(it, "number") }.orEmpty(),
            name = o?.let { str(it, "name") }.orEmpty(),
            region = o?.let { str(it, "region") }?.takeIf { it.isNotEmpty() },
            kind = o?.let { str(it, "kind") }?.takeIf { it.isNotEmpty() },
        )
    }

    private fun lastOf(root: LiveJson.Obj): LastCall? {
        val o = root.map["last"] as? LiveJson.Obj ?: return null
        return LastCall(
            atIso = str(o, "at").orEmpty(),
            text = str(o, "text").orEmpty(),
            flag = str(o, "flag")?.takeIf { it.isNotEmpty() },
        )
    }

    private fun lineOf(root: LiveJson.Obj): WireLine? {
        val who = whoOf(str(root, "who").orEmpty()) ?: return null
        return WireLine(
            id = str(root, "id").orEmpty(),
            who = who,
            text = str(root, "text").orEmpty(),
            final = boolOf(root, "final"),
            lang = str(root, "lang")?.takeIf { it.isNotEmpty() },
        )
    }

    private fun linesOf(root: LiveJson.Obj): List<WireLine> {
        val arr = root.map["lines"] as? LiveJson.Arr ?: return emptyList()
        return arr.items.mapNotNull { item -> (item as? LiveJson.Obj)?.let { lineOf(it) } }
    }

    private fun verdictOf(root: LiveJson.Obj): WireVerdict = WireVerdict(
        kind = str(root, "kind").orEmpty(),
        scenario = str(root, "scenario")?.takeIf { it.isNotEmpty() },
        typology = str(root, "typology")?.takeIf { it.isNotEmpty() },
        confidence = str(root, "confidence").orEmpty(),
        urgent = boolOf(root, "urgent"),
        released = boolOf(root, "released"),
        headline = str(root, "headline").orEmpty(),
        advice = str(root, "advice")?.takeIf { it.isNotEmpty() },
    )

    private fun versionOf(root: LiveJson.Obj): Int? = intOf(root, "v")

    private fun str(root: LiveJson.Obj, key: String): String? = (root.map[key] as? LiveJson.Str)?.value

    private fun boolOf(root: LiveJson.Obj, key: String): Boolean = (root.map[key] as? LiveJson.Bool)?.value == true

    private fun intOf(root: LiveJson.Obj, key: String): Int? = longOf(root, key)?.let { n ->
        if (n in Int.MIN_VALUE.toLong()..Int.MAX_VALUE.toLong()) n.toInt() else null
    }

    private fun longOf(root: LiveJson.Obj, key: String): Long? {
        val raw = (root.map[key] as? LiveJson.Num)?.raw ?: return null
        if (raw.any { it == '.' || it == 'e' || it == 'E' }) return null
        return raw.toLongOrNull()
    }

    private fun stringMap(root: LiveJson.Obj, key: String): Map<String, String> {
        val o = root.map[key] as? LiveJson.Obj ?: return emptyMap()
        val out = linkedMapOf<String, String>()
        for ((k, v) in o.map) {
            val s = (v as? LiveJson.Str)?.value ?: continue
            out[k] = s
        }
        return out
    }

    private fun takeGraphemes(text: String, max: Int): String {
        if (max <= 0) return ""
        val it = BreakIterator.getCharacterInstance()
        it.setText(text)
        var end = 0
        var count = 0
        while (count < max) {
            val next = it.next()
            if (next == BreakIterator.DONE) return text
            end = next
            count++
        }
        return text.substring(0, end)
    }
}

/** Factory defaults. Section 12 wins where it differs from the earlier table. */
object NotifyDefaults {
    fun settings(): NotifySettings = NotifySettings(
        events = NotifyEvent.entries.associateWith { eventSetting(it) },
        liveTranslate = "auto",
        ringPreviewOn = false,
        ringPreviewSecs = LiveFrames.RING_PREVIEW_SECS_DEFAULT,
        vendorIsland = "auto",
    )

    /** Flat key table, same keys the settings store will use. */
    fun table(): Map<String, String> {
        val out = linkedMapOf<String, String>()
        val s = settings()
        for ((event, setting) in s.events) {
            val key = eventKey(event)
            out["n.$key.on"] = if (setting.on) "true" else "false"
            out["n.$key.style"] = setting.style
            out["n.$key.sound"] = if (setting.sound) "on" else "off"
            out["n.$key.vibrate"] = if (setting.vibrate) "on" else "off"
            out["n.$key.lock"] = setting.lock
        }
        out["n.live.translate"] = s.liveTranslate
        out["n.ring_preview.on"] = if (s.ringPreviewOn) "true" else "false"
        out["n.ring_preview.secs"] = s.ringPreviewSecs.toString()
        out["n.island.vendor"] = s.vendorIsland
        return out
    }

    fun eventKey(event: NotifyEvent): String = when (event) {
        NotifyEvent.AI_LIVE -> "ai_live"
        NotifyEvent.IMPORTANT_CALL -> "important_call"
        NotifyEvent.URGENT -> "urgent"
        NotifyEvent.SCAM -> "scam"
        NotifyEvent.SUMMARY -> "summary"
        NotifyEvent.ERRAND_RESULT -> "errand_result"
        NotifyEvent.AI_QUESTION -> "ai_question"
        NotifyEvent.REMINDER -> "reminder"
    }

    private fun eventSetting(event: NotifyEvent): EventSetting = when (event) {
        NotifyEvent.AI_LIVE -> EventSetting(true, "float", sound = false, vibrate = false, lock = "system")
        NotifyEvent.IMPORTANT_CALL -> EventSetting(true, "full", sound = true, vibrate = true, lock = "full")
        NotifyEvent.URGENT -> EventSetting(true, "full", sound = true, vibrate = true, lock = "full")
        NotifyEvent.SCAM -> EventSetting(true, "tray", sound = false, vibrate = false, lock = "system")
        NotifyEvent.SUMMARY -> EventSetting(true, "tray", sound = true, vibrate = false, lock = "system")
        NotifyEvent.ERRAND_RESULT -> EventSetting(true, "banner", sound = true, vibrate = false, lock = "system")
        NotifyEvent.AI_QUESTION -> EventSetting(true, "banner", sound = true, vibrate = true, lock = "system")
        NotifyEvent.REMINDER -> EventSetting(true, "tray", sound = true, vibrate = false, lock = "system")
    }
}

/**
 * Ordered JSON. Object key order is kept so a golden line round-trips.
 * Not a general library: enough for the live-event file and `owner_note`.
 */
internal object LiveJson {
    fun parse(text: String): Json? = try {
        Parser(text).parse()
    } catch (_: IllegalArgumentException) {
        null
    }

    fun write(value: Json): String = buildString { appendJson(value) }

    private fun StringBuilder.appendJson(value: Json) {
        when (value) {
            is Obj -> {
                append('{')
                var first = true
                for ((k, v) in value.map) {
                    if (!first) append(',')
                    first = false
                    appendQuoted(k)
                    append(':')
                    appendJson(v)
                }
                append('}')
            }
            is Arr -> {
                append('[')
                var first = true
                for (item in value.items) {
                    if (!first) append(',')
                    first = false
                    appendJson(item)
                }
                append(']')
            }
            is Str -> appendQuoted(value.value)
            is Num -> append(value.raw)
            is Bool -> append(if (value.value) "true" else "false")
            Null -> append("null")
        }
    }

    private fun StringBuilder.appendQuoted(text: String) {
        append('"')
        for (ch in text) {
            when (ch) {
                '"' -> append("\\\"")
                '\\' -> append("\\\\")
                '\n' -> append("\\n")
                '\r' -> append("\\r")
                '\t' -> append("\\t")
                else -> if (ch.code < 0x20) append("\\u%04x".format(ch.code)) else append(ch)
            }
        }
        append('"')
    }

    sealed class Json {
        data class Obj(val map: Map<String, Json>) : Json()
        data class Arr(val items: List<Json>) : Json()
        data class Str(val value: String) : Json()
        data class Num(val raw: String) : Json()
        data class Bool(val value: Boolean) : Json()
        data object Null : Json()
    }

    private class Parser(private val s: String) {
        private var i = 0

        fun parse(): Json {
            val value = value()
            skip()
            if (i != s.length) fail("trailing")
            return value
        }

        private fun value(): Json {
            skip()
            if (i >= s.length) fail("end")
            return when (val c = s[i]) {
                '{' -> obj()
                '[' -> arr()
                '"' -> Str(str())
                't' -> lit("true", Bool(true))
                'f' -> lit("false", Bool(false))
                'n' -> lit("null", Null)
                '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9' -> num()
                else -> fail("value $c")
            }
        }

        private fun obj(): Obj {
            expect('{')
            val map = linkedMapOf<String, Json>()
            skip()
            if (peek('}')) {
                i++
                return Obj(map)
            }
            while (true) {
                skip()
                if (i >= s.length || s[i] != '"') fail("key")
                val key = str()
                skip()
                expect(':')
                map.remove(key)
                map[key] = value()
                skip()
                when {
                    peek(',') -> i++
                    peek('}') -> {
                        i++
                        return Obj(map)
                    }
                    else -> fail("object")
                }
            }
        }

        private fun arr(): Arr {
            expect('[')
            val items = mutableListOf<Json>()
            skip()
            if (peek(']')) {
                i++
                return Arr(items)
            }
            while (true) {
                items.add(value())
                skip()
                when {
                    peek(',') -> i++
                    peek(']') -> {
                        i++
                        return Arr(items)
                    }
                    else -> fail("array")
                }
            }
        }

        private fun str(): String {
            expect('"')
            val out = StringBuilder()
            while (i < s.length) {
                val c = s[i++]
                when (c) {
                    '"' -> return out.toString()
                    '\\' -> {
                        if (i >= s.length) fail("escape")
                        when (val e = s[i++]) {
                            '"', '\\', '/' -> out.append(e)
                            'b' -> out.append('\b')
                            'f' -> out.append('\u000C')
                            'n' -> out.append('\n')
                            'r' -> out.append('\r')
                            't' -> out.append('\t')
                            'u' -> {
                                if (i + 4 > s.length) fail("u")
                                val hex = s.substring(i, i + 4)
                                i += 4
                                val cp = hex.toIntOrNull(16) ?: fail("u")
                                out.append(cp.toChar())
                            }
                            else -> fail("escape")
                        }
                    }
                    else -> {
                        if (c.code < 0x20) fail("control")
                        out.append(c)
                    }
                }
            }
            fail("string")
        }

        private fun num(): Num {
            val start = i
            if (peek('-')) i++
            if (i >= s.length || !s[i].isDigit()) fail("num")
            if (s[i] == '0') {
                i++
            } else {
                while (i < s.length && s[i].isDigit()) i++
            }
            if (i < s.length && s[i] == '.') {
                i++
                if (i >= s.length || !s[i].isDigit()) fail("frac")
                while (i < s.length && s[i].isDigit()) i++
            }
            if (i < s.length && (s[i] == 'e' || s[i] == 'E')) {
                i++
                if (i < s.length && (s[i] == '+' || s[i] == '-')) i++
                if (i >= s.length || !s[i].isDigit()) fail("exp")
                while (i < s.length && s[i].isDigit()) i++
            }
            return Num(s.substring(start, i))
        }

        private fun lit(word: String, value: Json): Json {
            if (!s.startsWith(word, i)) fail(word)
            i += word.length
            return value
        }

        private fun expect(c: Char) {
            if (i >= s.length || s[i] != c) fail("expected $c")
            i++
        }

        private fun peek(c: Char): Boolean = i < s.length && s[i] == c

        private fun skip() {
            while (i < s.length && s[i].isWhitespace()) i++
        }

        private fun fail(why: String): Nothing = throw IllegalArgumentException(why)
    }
}

object LiveCallHub {
    fun onAgentFrame(ctx: Context, frame: JSONObject) {
        if (!BuildConfig.STANDALONE) return
        try {
            LiveFrames.ingest(frame.toString(), SeqCursor())
        } catch (_: Exception) {
        }
    }

    fun state(): LiveState? = null

    fun addListener(l: (LiveState?) -> Unit) {}

    fun removeListener(l: (LiveState?) -> Unit) {}

    fun act(ctx: Context, a: LiveAction): Boolean = false

    fun surfaceShown(kind: SurfaceKind, shown: Boolean) {}
}

interface LiveSurface {
    val kind: SurfaceKind
    fun render(ctx: Context, s: LiveState?)
}

object LiveSurfaces {
    private val items = linkedMapOf<SurfaceKind, LiveSurface>()

    fun register(surface: LiveSurface) {
        items[surface.kind] = surface
    }

    fun get(kind: SurfaceKind): LiveSurface? = items[kind]
}

object NotificationEnhancers {
    fun enhance(ctx: Context, b: NotificationCompat.Builder, s: LiveState): Enhanced =
        Enhanced(promoted = false, vendor = null)
}

/**
 * Shell. Returns the channel id and importance the app uses today.
 * Call sites move onto [channel] and [decorate] in this step; creating the
 * channel stays in those call sites until they are rewired, then this object
 * creates the same channel. The notify-policy block replaces the body.
 */
object NotifyPolicy {
    fun channel(ctx: Context, e: NotifyEvent): String {
        val id = currentChannelId(e)
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return id
        val channel = NotificationChannel(id, channelName(ctx, e), currentImportance(e))
        if (e == NotifyEvent.AI_LIVE) {
            channel.setSound(null, null)
            channel.enableVibration(false)
            channel.setShowBadge(false)
            channel.lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        nm.createNotificationChannel(channel)
        return id
    }

    /** Channels the app has today that are not one of the eight events (ring, missed, pause, service). */
    fun legacyChannel(
        ctx: Context,
        id: String,
        name: String,
        importance: Int,
        silent: Boolean = false,
    ): String {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return id
        val channel = NotificationChannel(id, name, importance)
        if (silent) {
            channel.setSound(null, null)
            channel.enableVibration(false)
        }
        nm.createNotificationChannel(channel)
        return id
    }

    private fun channelName(ctx: Context, e: NotifyEvent): String = when (currentChannelId(e)) {
        "bageo_live_call" -> resString(ctx, "sa_channel_live_call", "通話中")
        "bageo_owner_calls" -> resString(ctx, "sa_channel_owner_calls", "重要來電與急事接聽")
        else -> resString(ctx, "sa_channel_summaries", "AI 通話摘要")
    }

    private fun resString(ctx: Context, name: String, fallback: String): String = try {
        val id = ctx.resources.getIdentifier(name, "string", ctx.packageName)
        if (id != 0) ctx.getString(id) else fallback
    } catch (_: Exception) {
        fallback
    }

    fun decorate(
        ctx: Context,
        b: NotificationCompat.Builder,
        e: NotifyEvent,
    ): NotificationCompat.Builder = b

    fun settings(ctx: Context): NotifySettings = NotifyDefaults.settings()

    /** Same id the app already creates for this event. Not a new hashed id. */
    fun currentChannelId(e: NotifyEvent): String = when (e) {
        NotifyEvent.AI_LIVE -> "bageo_live_call"
        NotifyEvent.IMPORTANT_CALL, NotifyEvent.URGENT -> "bageo_owner_calls"
        NotifyEvent.SCAM,
        NotifyEvent.SUMMARY,
        NotifyEvent.ERRAND_RESULT,
        NotifyEvent.AI_QUESTION,
        NotifyEvent.REMINDER,
        -> "bageo_call_summaries"
    }

    /** Same importance as the channel id above. Unused events share the summary channel. */
    fun currentImportance(e: NotifyEvent): Int = when (currentChannelId(e)) {
        "bageo_live_call", "bageo_owner_calls" -> NotificationManager.IMPORTANCE_HIGH
        else -> NotificationManager.IMPORTANCE_DEFAULT
    }
}
