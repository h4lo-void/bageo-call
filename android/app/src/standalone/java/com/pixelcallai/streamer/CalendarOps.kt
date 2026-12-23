// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.ResolverStyle
import java.time.temporal.ChronoUnit

/*
 * The rules of the phone's calendar, without Android: [PhoneCalendar] gives them the provider
 * as a [CalendarStore]. All times on the wire are local `YYYY-MM-DDTHH:MM`: of the zone the
 * request names for them, else (writing) the phone's or (reading) the event's own.
 */

/** `calendar` in the hello and in `status`. */
internal const val CAL_RW = "rw"
internal const val CAL_READ = "r"
internal const val CAL_NONE = "none"

/** `CalendarContract` values, repeated here so the rules run in a unit test. */
internal const val AVAILABILITY_FREE = 1
internal const val ATTENDEE_DECLINED = 2
internal const val EVENT_CANCELED = 2
/** `CAL_ACCESS_CONTRIBUTOR`: the lowest level that may add events. */
internal const val ACCESS_CONTRIBUTOR = 500

private const val DAY_MS = 86_400_000L

/**
 * The capability as last found, so that reporting it never asks the calendar provider. Only
 * [refresh] does, on [PhoneCalendar]'s thread. Permissions are checked by the caller at
 * the time of asking. Until the first answer it is `r` at most: never more than is so.
 */
internal class CalendarCapability {
    /** There is a calendar to write into; null = not looked yet, or cannot look. */
    private var writable: Boolean? = null
    private var reported: String? = null

    @Synchronized
    fun current(read: Boolean, write: Boolean): String = when {
        !read -> CAL_NONE
        write && writable == true -> CAL_RW
        else -> CAL_READ
    }

    /** [current], noted as what the agent was told. */
    @Synchronized
    fun report(read: Boolean, write: Boolean): String = current(read, write).also { reported = it }

    /**
     * Look again, only with both permissions ([query] null = cannot look now). True when the
     * agent should be told: the first answer, or another capability than it was told.
     */
    fun refresh(read: Boolean, write: Boolean, query: () -> Boolean?): Boolean {
        val found = if (read && write) query() else null
        return synchronized(this) {
            val first = writable == null && found != null
            writable = found
            first || current(read, write) != reported
        }
    }
}

internal data class CalInfo(
    val id: Long,
    val name: String,
    val account: String,
    val accessLevel: Int,
    val visible: Boolean,
    val synced: Boolean,
    val primary: Boolean,
) {
    val writable: Boolean get() = synced && accessLevel >= ACCESS_CONTRIBUTOR
}

/** One occurrence from `Instances`: times and what decides whether it keeps the owner busy. */
internal data class CalInstance(
    val eventId: Long,
    val beginMs: Long,
    val endMs: Long,
    val allDay: Boolean,
    val availability: Int,
    val status: Int,
    val selfStatus: Int,
)

/** One row of `Events`, read for an event Bageo may have written. */
internal data class CalEvent(
    val id: Long,
    val startMs: Long,
    val endMs: Long,
    val description: String,
    val appUri: String,
    val deleted: Boolean,
    val allDay: Boolean,
    val recurring: Boolean,
    val calendarId: Long,
    /** The zone it was written in; empty = not known. */
    val zone: String = "",
)

internal data class CalNewEvent(
    val calendarId: Long,
    val startMs: Long,
    val endMs: Long,
    val zone: String,
    val title: String,
    val description: String,
    val appUri: String,
)

/** A reminder no longer than a week before; anything else is none. */
internal const val MAX_REMINDER_MIN = 7 * 24 * 60

internal data class CalAccess(val unlocked: Boolean, val read: Boolean, val write: Boolean)

/**
 * The calendar provider. Every call may throw [SecurityException] (the permission is gone) or
 * anything else (the provider failed).
 */
internal interface CalendarStore {
    fun access(): CalAccess
    fun calendars(): List<CalInfo>
    /** The calendar the owner picked to write into; null = none picked. */
    fun chosenWrite(): Long?
    /** Calendars the owner does not want looked at. */
    fun excluded(): Set<Long>
    /** The calendar an event of Bageo's was last seen in; null = not known. */
    fun calendarOf(eventId: Long): Long?
    fun rememberCalendar(eventId: Long, calendarId: Long)
    fun instances(calendarIds: Set<Long>, beginMs: Long, endMs: Long): List<CalInstance>
    /** Null = no such row. */
    fun event(id: Long): CalEvent?
    /** Events not deleted that carry the mark of [tag]. */
    fun findByTag(tag: String): List<CalEvent>
    /** The new event's id, or null when the provider did not take it. */
    fun insert(event: CalNewEvent): Long?
    fun update(id: Long, startMs: Long, endMs: Long, zone: String)
    /** Only the event's description. */
    fun describe(id: Long, description: String)
    fun delete(id: Long)
    /** A system reminder [minutes] before the event. */
    fun remind(id: Long, minutes: Int)
}

internal data class CalItem(val tag: String, val eventId: String, val start: String, val end: String, val zone: String = "")

internal data class CalItemState(
    val tag: String,
    val eventId: String,
    /** `same`, `moved`, `deleted`, `unknown`. */
    val state: String,
    val start: String,
    val end: String,
    /** Of one that is there: the zone [start] is in, and its offset from UTC there, in seconds. */
    val zone: String = "",
    val utcOffset: Int? = null,
)

internal sealed class CalRequest {
    abstract val id: String

    data class Busy(override val id: String, val from: String, val to: String, val exclude: String = "") : CalRequest()

    data class Book(
        override val id: String,
        val tag: String,
        val start: String,
        val end: String,
        val buffer: Int,
        val force: Boolean,
        val title: String,
        val description: String,
        /** 0 = no reminder. */
        val reminderMinutes: Int = 0,
        val zone: String = "",
    ) : CalRequest()

    data class Move(
        override val id: String,
        val tag: String,
        val eventId: String,
        val oldStart: String,
        val oldEnd: String,
        val start: String,
        val end: String,
        val buffer: Int,
        val force: Boolean,
        /** Of [oldStart] and [oldEnd]. */
        val zone: String = "",
        /** Of [start] and [end]; empty = as [zone]. */
        val newZone: String = "",
    ) : CalRequest()

    data class Cancel(
        override val id: String,
        val tag: String,
        val eventId: String,
        val start: String,
        val end: String,
        val zone: String = "",
    ) : CalRequest()

    data class Describe(
        override val id: String,
        val tag: String,
        val eventId: String,
        val description: String,
    ) : CalRequest()

    data class Status(override val id: String, val items: List<CalItem>) : CalRequest()

    /** An `op` the phone does not know, or a request it cannot read. */
    data class Invalid(override val id: String) : CalRequest()
}

internal data class CalReply(
    val id: String,
    val error: String? = null,
    val busy: List<Pair<String, String>>? = null,
    val eventId: String? = null,
    val now: String? = null,
    val zone: String? = null,
    val items: List<CalItemState>? = null,
    /** Of a written event: the offset from UTC at its start, in the zone it was written in. */
    val utcOffset: Int? = null,
) {
    val ok: Boolean get() = error == null
}

private class CalFailure(val code: String, val eventId: String? = null) : Exception()

private val LOCAL_FORMAT: DateTimeFormatter =
    DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm").withResolverStyle(ResolverStyle.STRICT)

internal fun parseLocal(text: String): LocalDateTime? = try {
    LocalDateTime.parse(text, LOCAL_FORMAT)
} catch (_: Exception) {
    null
}

internal fun formatLocal(time: LocalDateTime): String = LOCAL_FORMAT.format(time)

internal fun localOf(ms: Long, zone: ZoneId): LocalDateTime = LocalDateTime.ofInstant(Instant.ofEpochMilli(ms), zone)

/** The instant of a local time; null when the clocks jump over it. A repeated time is the first one. */
internal fun instantOf(local: LocalDateTime, zone: ZoneId): Long? {
    if (zone.rules.getValidOffsets(local).isEmpty()) return null
    return local.atZone(zone).toInstant().toEpochMilli()
}

internal fun zoneOf(id: String): ZoneId? = if (id.isEmpty()) {
    null
} else {
    try {
        ZoneId.of(id)
    } catch (_: Exception) {
        null
    }
}

private fun offsetAt(ms: Long, zone: ZoneId): Int = zone.rules.getOffset(Instant.ofEpochMilli(ms)).totalSeconds

/** The instant of a `YYYY-MM-DDTHH:MM` to show; a time the clocks jump over moves past the jump. */
internal fun stampMillis(stamp: String, zone: ZoneId): Long? =
    parseLocal(stamp)?.let { instantOf(it, zone) ?: it.atZone(zone).toInstant().toEpochMilli() }

/** `dev:<number>`, the id of an event on this phone; null for anything else. */
internal fun parseEventId(text: String): Long? =
    if (EVENT_ID.matches(text)) text.substring(4).toLongOrNull() else null

private val EVENT_ID = Regex("^dev:[0-9]{1,19}$")

internal fun eventIdOf(id: Long): String = "dev:$id"

internal fun isBusy(i: CalInstance): Boolean =
    i.availability != AVAILABILITY_FREE && i.selfStatus != ATTENDEE_DECLINED && i.status != EVENT_CANCELED

/**
 * The local time an occurrence takes up. An all-day event is stored at UTC midnight: its UTC
 * dates are the local days. A timed one is cut where the clocks change, so that every local
 * time it passes is in one of the spans (the repeated hour included).
 */
internal fun localSpans(i: CalInstance, zone: ZoneId): List<Pair<LocalDateTime, LocalDateTime>> {
    if (i.allDay) {
        val first = localOf(i.beginMs, ZoneOffset.UTC).toLocalDate()
        var end = localOf(i.endMs + DAY_MS - 1, ZoneOffset.UTC).toLocalDate()
        if (!end.isAfter(first)) end = first.plusDays(1)
        return listOf(first.atStartOfDay() to end.atStartOfDay())
    }
    val spans = mutableListOf<Pair<LocalDateTime, LocalDateTime>>()
    var from = Instant.ofEpochMilli(i.beginMs)
    val to = Instant.ofEpochMilli(i.endMs)
    while (from.isBefore(to)) {
        val change = zone.rules.nextTransition(from)?.instant
        val cut = if (change != null && change.isBefore(to)) change else to
        val offset = zone.rules.getOffset(from)
        spans += LocalDateTime.ofInstant(from, offset) to LocalDateTime.ofInstant(cut, offset)
        from = cut
    }
    return spans
}

private fun wholeMinuteUp(t: LocalDateTime): LocalDateTime {
    val down = t.truncatedTo(ChronoUnit.MINUTES)
    return if (down == t) t else down.plusMinutes(1)
}

/**
 * Cut to [from]..[to], sorted, with overlapping and touching spans joined. Widened to whole
 * minutes: a span is sent in minutes, and one that starts where it ends would be refused.
 */
internal fun clipAndMerge(
    spans: List<Pair<LocalDateTime, LocalDateTime>>,
    from: LocalDateTime,
    to: LocalDateTime,
): List<Pair<LocalDateTime, LocalDateTime>> {
    val out = mutableListOf<Pair<LocalDateTime, LocalDateTime>>()
    val cut = spans
        .map { maxOf(it.first.truncatedTo(ChronoUnit.MINUTES), from) to minOf(wholeMinuteUp(it.second), to) }
        .filter { it.first.isBefore(it.second) }
        .sortedBy { it.first }
    for (span in cut) {
        val last = out.lastOrNull()
        if (last != null && !span.first.isAfter(last.second)) {
            out[out.size - 1] = last.first to maxOf(last.second, span.second)
        } else {
            out += span
        }
    }
    return out
}

/** Calendars looked at: shown and not turned off, and always the one Bageo writes into. */
internal fun watchedCalendars(all: List<CalInfo>, excluded: Set<Long>, writeId: Long?): Set<Long> =
    all.filter { (it.visible && it.id !in excluded) || it.id == writeId }.map { it.id }.toSet()

/** The picked calendar while it can be written; else, with none picked, the primary or the first. */
internal fun writeCalendar(all: List<CalInfo>, chosen: Long?): CalInfo? {
    val writable = all.filter { it.writable }
    if (chosen != null) return writable.firstOrNull { it.id == chosen }
    return writable.firstOrNull { it.primary } ?: writable.firstOrNull()
}

internal fun appUri(tag: String): String = "bageo://appt/$tag"

internal fun refLine(tag: String): String = "Bageo ref: $tag"

/** The event carries Bageo's own mark for [tag]; a like title or time is never enough. */
internal fun hasMark(appUri: String, description: String, tag: String): Boolean =
    tag.isNotEmpty() && (appUri == appUri(tag) || description.lineSequence().any { it.trim() == refLine(tag) })

/** An event Bageo wrote: noted when it was written or seen, or carrying its mark. */
internal fun isOwnEvent(e: CalEvent?, noted: Boolean): Boolean =
    noted || (e != null && (e.appUri.startsWith(appUri("")) && e.appUri.length > appUri("").length ||
        e.description.lineSequence().any { it.trim().startsWith(refLine("")) }))

internal fun withRefLine(description: String, tag: String): String = when {
    description.lineSequence().any { it.trim() == refLine(tag) } -> description
    description.isBlank() -> refLine(tag)
    else -> description.trimEnd() + "\n" + refLine(tag)
}

/** Enough of an account to tell two calendars of one name apart. */
internal fun maskAccount(account: String): String {
    val at = account.lastIndexOf('@')
    val name = if (at >= 0) account.substring(0, at) else account
    val domain = if (at >= 0) account.substring(at) else ""
    return name.take(2.coerceAtMost((name.length - 1).coerceAtLeast(0))) + "***" + domain
}

/**
 * The six operations. Not thread safe: [PhoneCalendar] runs them one at a time.
 *
 * The replies to the last [REPLAY_LIMIT] `book`, `move` and `cancel` ids are kept and sent
 * again after a reconnect ([replies]); one that succeeded also answers a repeat of its id.
 */
internal class CalendarOps(
    private val store: CalendarStore,
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
    private val nowMs: () -> Long = { System.currentTimeMillis() },
) {
    private val kept = LinkedHashMap<String, CalReply>()

    fun replies(): List<CalReply> = kept.values.toList()

    fun run(request: CalRequest): CalReply {
        val id = request.id
        if (id.isEmpty() || id.length > MAX_ID_LENGTH) return CalReply(id, "bad_request")
        val writes = request is CalRequest.Book || request is CalRequest.Move || request is CalRequest.Cancel
        if (writes) kept[id]?.takeIf { it.ok }?.let { return it }
        val reply = try {
            when (request) {
                is CalRequest.Busy -> busy(request)
                is CalRequest.Book -> book(request)
                is CalRequest.Move -> move(request)
                is CalRequest.Cancel -> cancel(request)
                is CalRequest.Describe -> describe(request)
                is CalRequest.Status -> status(request)
                is CalRequest.Invalid -> CalReply(id, "bad_request")
            }
        } catch (e: CalFailure) {
            CalReply(id, e.code, eventId = e.eventId)
        } catch (_: SecurityException) {
            CalReply(id, "no_permission")
        } catch (_: Exception) {
            CalReply(id, "provider_error")
        }
        if (writes) {
            kept.remove(id)
            kept[id] = reply
            while (kept.size > REPLAY_LIMIT) kept.remove(kept.keys.first())
        }
        return reply
    }

    private fun requireAccess(write: Boolean) {
        val access = store.access()
        if (!access.unlocked) throw CalFailure("locked")
        if (!access.read) throw CalFailure("no_permission")
        if (write && !access.write) throw CalFailure("read_only")
    }

    private fun span(start: String, end: String): Pair<LocalDateTime, LocalDateTime> {
        val a = parseLocal(start)
        val b = parseLocal(end)
        if (a == null || b == null || !a.isBefore(b)) throw CalFailure("bad_time")
        return a to b
    }

    /** The instants to write: both times must exist, the end after the start. */
    private fun instants(start: String, end: String, zone: ZoneId): Pair<Long, Long> {
        val (a, b) = span(start, end)
        val from = instantOf(a, zone) ?: throw CalFailure("bad_time")
        var to = instantOf(b, zone) ?: throw CalFailure("bad_time")
        // An end inside the repeated hour may have to be its second time.
        if (to <= from) to = b.atZone(zone).withLaterOffsetAtOverlap().toInstant().toEpochMilli()
        if (to <= from) throw CalFailure("bad_time")
        return from to to
    }

    private fun busySpans(
        from: LocalDateTime,
        to: LocalDateTime,
        exclude: Long?,
        zone: ZoneId,
    ): List<Pair<LocalDateTime, LocalDateTime>> {
        val all = store.calendars()
        val watched = watchedCalendars(all, store.excluded(), writeCalendar(all, store.chosenWrite())?.id)
        // Nothing to look at is not the same as free.
        if (watched.isEmpty()) throw CalFailure("no_calendar")
        // A day more on both sides: all-day events sit on UTC dates.
        val begin = from.atZone(zone).toInstant().toEpochMilli() - DAY_MS
        val end = to.atZone(zone).withLaterOffsetAtOverlap().toInstant().toEpochMilli() + DAY_MS
        val spans = store.instances(watched, begin, end)
            .filter { it.eventId != exclude && isBusy(it) }
            .flatMap { localSpans(it, zone) }
        return clipAndMerge(spans, from, to)
    }

    private fun requireFree(start: String, end: String, buffer: Int, exclude: Long?, zone: ZoneId) {
        val (a, b) = span(start, end)
        val gap = buffer.coerceIn(0, MAX_BUFFER_MIN).toLong()
        if (busySpans(a.minusMinutes(gap), b.plusMinutes(gap), exclude, zone).isNotEmpty()) throw CalFailure("taken")
    }

    private fun isAt(e: CalEvent, start: String, end: String, zone: ZoneId): Boolean =
        !e.allDay && !e.recurring &&
            formatLocal(localOf(e.startMs, zone)) == start && formatLocal(localOf(e.endMs, zone)) == end

    /** Read the event back: there, ours, and at the time asked for. */
    private fun verify(eventId: Long, tag: String, start: String, end: String, zone: ZoneId) {
        val ok = try {
            val e = store.event(eventId)
            e != null && !e.deleted && hasMark(e.appUri, e.description, tag) && isAt(e, start, end, zone)
        } catch (_: Exception) {
            false
        }
        // With the id, so that what was written can still be deleted later.
        if (!ok) throw CalFailure("unverified", eventIdOf(eventId))
    }

    private fun written(id: String, eventId: Long, startMs: Long, at: ZoneId): CalReply {
        val here = zone()
        return CalReply(
            id,
            eventId = eventIdOf(eventId),
            now = formatLocal(localOf(nowMs(), here)),
            zone = here.id,
            utcOffset = offsetAt(startMs, at),
        )
    }

    /**
     * The zone the times of an event of ours are read in. A request without one is of a record
     * from before zones were kept: its times are of the event's own zone, wherever the phone is
     * now, and the agent takes that zone over from the answer to `status`.
     */
    private fun zoneFor(asked: String, e: CalEvent): ZoneId = zoneOf(asked) ?: zoneOf(e.zone) ?: zone()

    /** [requireFree] for instants: busy times are looked up in the phone's zone now. */
    private fun requireFreeAt(startMs: Long, endMs: Long, buffer: Int, exclude: Long?) {
        val here = zone()
        requireFree(formatLocal(localOf(startMs, here)), formatLocal(localOf(endMs, here)), buffer, exclude, here)
    }

    private fun busy(r: CalRequest.Busy): CalReply {
        requireAccess(write = false)
        val (from, to) = span(r.from, r.to)
        val exclude = if (r.exclude.isEmpty()) null else parseEventId(r.exclude) ?: throw CalFailure("bad_request")
        val zone = zone()
        return CalReply(
            r.id,
            busy = busySpans(from, to, exclude, zone).map { formatLocal(it.first) to formatLocal(it.second) },
            now = formatLocal(localOf(nowMs(), zone)),
            zone = zone.id,
        )
    }

    private fun book(r: CalRequest.Book): CalReply {
        requireAccess(write = true)
        if (!TAG_SHAPE.matches(r.tag)) throw CalFailure("bad_request")
        val zone = zoneOf(r.zone) ?: zone()
        val (startMs, endMs) = instants(r.start, r.end, zone)
        // The same tag sent again: the event is there, never write a second one.
        val earlier = store.findByTag(r.tag).filter { !it.deleted && hasMark(it.appUri, it.description, r.tag) }
        if (earlier.isNotEmpty()) {
            val same = earlier.firstOrNull { isAt(it, r.start, r.end, zone) } ?: throw CalFailure("changed")
            verify(same.id, r.tag, r.start, r.end, zone)
            store.rememberCalendar(same.id, same.calendarId)
            return written(r.id, same.id, startMs, zone)
        }
        val all = store.calendars()
        val chosen = store.chosenWrite()
        val target = writeCalendar(all, chosen)
            ?: throw CalFailure(if (chosen == null && all.isNotEmpty()) "read_only" else "no_calendar")
        if (!r.force) requireFreeAt(startMs, endMs, r.buffer, null)
        val eventId = store.insert(
            CalNewEvent(
                calendarId = target.id,
                startMs = startMs,
                endMs = endMs,
                zone = zone.id,
                title = r.title,
                description = withRefLine(r.description, r.tag),
                appUri = appUri(r.tag),
            ),
        ) ?: throw CalFailure("provider_error")
        store.rememberCalendar(eventId, target.id)
        verify(eventId, r.tag, r.start, r.end, zone)
        if (r.reminderMinutes in 1..MAX_REMINDER_MIN) {
            // The booking is written: a reminder that fails does not undo it.
            try {
                store.remind(eventId, r.reminderMinutes)
            } catch (_: Exception) {
            }
        }
        return written(r.id, eventId, startMs, zone)
    }

    /** The event Bageo may change: still there and carrying its mark. */
    private fun ownEvent(eventId: Long, tag: String): CalEvent {
        val e = store.event(eventId)
        if (e == null || e.deleted) throw CalFailure("gone")
        if (!hasMark(e.appUri, e.description, tag)) throw CalFailure("changed")
        return e
    }

    private fun move(r: CalRequest.Move): CalReply {
        requireAccess(write = true)
        val eventId = parseEventId(r.eventId) ?: throw CalFailure("bad_request")
        if (!TAG_SHAPE.matches(r.tag)) throw CalFailure("bad_request")
        val e = ownEvent(eventId, r.tag)
        val before = zoneFor(r.zone, e)
        val zone = zoneOf(r.newZone) ?: before
        val (startMs, endMs) = instants(r.start, r.end, zone)
        store.rememberCalendar(eventId, e.calendarId)
        // Already there (a repeat after a restart).
        if (isAt(e, r.start, r.end, zone)) return written(r.id, eventId, startMs, zone)
        if (!isAt(e, r.oldStart, r.oldEnd, before)) throw CalFailure("changed")
        if (!r.force) requireFreeAt(startMs, endMs, r.buffer, eventId)
        store.update(eventId, startMs, endMs, zone.id)
        verify(eventId, r.tag, r.start, r.end, zone)
        return written(r.id, eventId, startMs, zone)
    }

    private fun cancel(r: CalRequest.Cancel): CalReply {
        requireAccess(write = true)
        val eventId = parseEventId(r.eventId) ?: throw CalFailure("bad_request")
        if (!TAG_SHAPE.matches(r.tag)) throw CalFailure("bad_request")
        val e = ownEvent(eventId, r.tag)
        if (!isAt(e, r.start, r.end, zoneFor(r.zone, e))) throw CalFailure("changed")
        store.delete(eventId)
        val gone = try {
            store.event(eventId)?.deleted != false
        } catch (_: Exception) {
            false
        }
        if (!gone) throw CalFailure("unverified", eventIdOf(eventId))
        return CalReply(r.id)
    }

    /** Another description for its own event, wherever the owner has moved it; nothing else of it changes. */
    private fun describe(r: CalRequest.Describe): CalReply {
        requireAccess(write = true)
        val eventId = parseEventId(r.eventId) ?: throw CalFailure("bad_request")
        if (!TAG_SHAPE.matches(r.tag)) throw CalFailure("bad_request")
        val e = ownEvent(eventId, r.tag)
        val description = withRefLine(r.description, r.tag)
        if (e.description != description) store.describe(eventId, description)
        val ok = try {
            store.event(eventId)?.let { !it.deleted && it.description == description } == true
        } catch (_: Exception) {
            false
        }
        if (!ok) throw CalFailure("unverified", eventIdOf(eventId))
        return CalReply(r.id, eventId = eventIdOf(eventId))
    }

    private fun status(r: CalRequest.Status): CalReply {
        requireAccess(write = false)
        // With no calendar at all, or the picked one gone (an account taken off), a missing
        // row says nothing.
        val all = store.calendars()
        val chosen = store.chosenWrite()
        val present = all.filter { it.synced }.map { it.id }.toSet()
        if (all.isEmpty() || (chosen != null && chosen !in present)) throw CalFailure("no_calendar")
        return CalReply(r.id, items = r.items.map { itemState(it, present) })
    }

    private fun itemState(item: CalItem, present: Set<Long>): CalItemState {
        fun answer(state: String, start: String = item.start, end: String = item.end) =
            CalItemState(item.tag, item.eventId, state, start, end)
        val eventId = parseEventId(item.eventId) ?: return answer("unknown")
        return try {
            val e = store.event(eventId)
            when {
                // Gone under this id, but the mark is still around (a re-sync): not deleted.
                // A row that is gone altogether counts only while its calendar is still there.
                e == null || e.deleted -> {
                    val sure = e != null || store.calendarOf(eventId)?.let { it in present } == true
                    answer(if (sure && store.findByTag(item.tag).isEmpty()) "deleted" else "unknown")
                }
                !hasMark(e.appUri, e.description, item.tag) || e.allDay || e.recurring -> answer("unknown")
                else -> {
                    store.rememberCalendar(eventId, e.calendarId)
                    val zone = zoneFor(item.zone, e)
                    val start = localOf(e.startMs, zone)
                    val end = localOf(e.endMs, zone)
                    when {
                        // With the zone it was read in: an older record of the agent's has none.
                        isAt(e, item.start, item.end, zone) ->
                            answer("same").copy(zone = zone.id, utcOffset = offsetAt(e.startMs, zone))
                        // The agent takes no times that end where they start (to the minute).
                        formatLocal(start) >= formatLocal(end) -> answer("unknown")
                        else -> answer("moved", formatLocal(start), formatLocal(end))
                            .copy(zone = zone.id, utcOffset = offsetAt(e.startMs, zone))
                    }
                }
            }
        } catch (_: Exception) {
            answer("unknown")
        }
    }

    private companion object {
        const val REPLAY_LIMIT = 20
        const val MAX_ID_LENGTH = 64
        const val MAX_BUFFER_MIN = 24 * 60
        /** Also keeps `%` and `_` out of the mark search. */
        val TAG_SHAPE = Regex("^[A-Za-z0-9._:-]{1,128}$")
    }
}
