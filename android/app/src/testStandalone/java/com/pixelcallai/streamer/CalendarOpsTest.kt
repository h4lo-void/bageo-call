// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

class CalendarOpsTest {
    private val utc = ZoneId.of("Etc/UTC")

    private fun ms(local: String, zone: ZoneId = utc): Long = instantOf(LocalDateTime.parse(local), zone)!!

    private fun cal(
        id: Long,
        visible: Boolean = true,
        access: Int = 700,
        synced: Boolean = true,
        primary: Boolean = false,
        name: String = "Test $id",
    ) = CalInfo(id, name, "tester@example.com", access, visible, synced, primary)

    @Test
    fun onlyBageoEventsMayBeOpened() {
        fun event(uri: String = "", description: String = "") =
            CalEvent(7, 0, 1, description, uri, deleted = false, allDay = false, recurring = false, calendarId = 1)
        assertTrue(isOwnEvent(event(uri = appUri("tag-1")), noted = false))
        assertTrue(isOwnEvent(event(description = "x\n" + refLine("tag-1")), noted = false))
        assertTrue(isOwnEvent(null, noted = true))
        assertFalse(isOwnEvent(null, noted = false))
        assertFalse(isOwnEvent(event(uri = "bageo://appt/", description = "Bageo ref: "), noted = false))
        assertFalse(isOwnEvent(event(uri = "other://appt/tag-1", description = "Dentist"), noted = false))
    }

    private inner class Fake : CalendarStore {
        var granted = CalAccess(unlocked = true, read = true, write = true)
        var cals = listOf(cal(1, primary = true))
        var picked: Long? = null
        var off = emptySet<Long>()
        var occurrences = mutableListOf<CalInstance>()
        var askedCalendars = emptySet<Long>()
        val events = LinkedHashMap<Long, CalEvent>()
        var inserts = 0
        var updates = 0
        /** What the provider does to a written time (read-back must notice). */
        var shiftMs = 0L
        var failDelete = false
        var failRead = false
        private var next = 40L

        override fun access() = granted
        override fun calendars() = cals
        override fun chosenWrite() = picked
        override fun excluded() = off

        val seenIn = HashMap<Long, Long>()

        override fun calendarOf(eventId: Long) = seenIn[eventId]

        override fun rememberCalendar(eventId: Long, calendarId: Long) {
            seenIn[eventId] = calendarId
        }

        override fun instances(calendarIds: Set<Long>, beginMs: Long, endMs: Long): List<CalInstance> {
            askedCalendars = calendarIds
            val own = events.values.filter { !it.deleted }.map { CalInstance(it.id, it.startMs, it.endMs, false, 0, 1, 0) }
            return (occurrences + own).filter { it.beginMs <= endMs && it.endMs >= beginMs }
        }

        override fun event(id: Long): CalEvent? {
            if (failRead) throw IllegalStateException("provider")
            return events[id]
        }

        override fun findByTag(tag: String) = events.values.filter { !it.deleted && hasMark(it.appUri, it.description, tag) }

        override fun insert(event: CalNewEvent): Long {
            inserts++
            val id = ++next
            events[id] = CalEvent(
                id, event.startMs + shiftMs, event.endMs + shiftMs, event.description, event.appUri,
                deleted = false, allDay = false, recurring = false, calendarId = event.calendarId, zone = event.zone,
            )
            return id
        }

        override fun update(id: Long, startMs: Long, endMs: Long, zone: String) {
            updates++
            events[id] = events.getValue(id).copy(startMs = startMs + shiftMs, endMs = endMs + shiftMs, zone = zone)
        }

        /** The provider takes no new description. */
        var failDescribe = false

        override fun describe(id: Long, description: String) {
            if (!failDescribe) events[id] = events.getValue(id).copy(description = description)
        }

        override fun delete(id: Long) {
            if (!failDelete) events[id] = events.getValue(id).copy(deleted = true)
        }

        val reminders = LinkedHashMap<Long, Int>()
        var failRemind = false

        override fun remind(id: Long, minutes: Int) {
            if (failRemind) throw IllegalStateException("provider")
            reminders[id] = minutes
        }
    }

    private val store = Fake()
    private val ops = CalendarOps(store, { utc }, { ms("2030-01-07T09:12") })

    @Test
    fun anotherZoneOfThePhoneIsNoChangeByTheOwner() {
        var here = ZoneId.of("Asia/Taipei")
        val travelled = CalendarOps(store, { here }, { ms("2030-01-07T09:12") })
        val written = travelled.run(CalRequest.Book("r1", "tag-1", "2030-01-08T10:00", "2030-01-08T11:00", 0, false, "", ""))
        val event = written.eventId!!
        here = ZoneId.of("Asia/Tokyo")
        fun state(zone: String) = travelled.run(
            CalRequest.Status("s", listOf(CalItem("tag-1", event, "2030-01-08T10:00", "2030-01-08T11:00", zone))),
        ).items!!.single()
        // With the zone on the record, and without one (an older record).
        assertEquals("same", state("Asia/Taipei").state)
        val older = state("")
        assertEquals(listOf("same", "2030-01-08T10:00", "Asia/Taipei"), listOf(older.state, older.start, older.zone))
        assertEquals(8 * 3600, older.utcOffset)
        // The owner moves it: seen, and said in the zone it was agreed in.
        val id = event.removePrefix("dev:").toLong()
        val e = store.events.getValue(id)
        store.events[id] = e.copy(startMs = e.startMs + 3_600_000, endMs = e.endMs + 3_600_000, zone = "Asia/Tokyo")
        val moved = state("Asia/Taipei")
        assertEquals(listOf("moved", "2030-01-08T11:00", "Asia/Taipei"), listOf(moved.state, moved.start, moved.zone))
        assertEquals(8 * 3600, moved.utcOffset)
        store.events[id] = e
        // Moved without a zone, as an older record is: both times are of the event's zone.
        val shifted = travelled.run(
            CalRequest.Move("m1", "tag-1", event, "2030-01-08T10:00", "2030-01-08T11:00", "2030-01-08T13:00", "2030-01-08T14:00", 0, false),
        )
        assertNull(shifted.error)
        assertEquals(8 * 3600, shifted.utcOffset)
        assertEquals(ms("2030-01-08T13:00", ZoneId.of("Asia/Taipei")), store.events.getValue(id).startMs)
        store.events[id] = e
        assertNull(travelled.run(CalRequest.Cancel("c1", "tag-1", event, "2030-01-08T10:00", "2030-01-08T11:00")).error)
    }

    @Test
    fun timesAreWrittenInTheZoneAskedForAcrossAClockChange() {
        val here = ZoneId.of("Asia/Tokyo")
        val there = ZoneId.of("America/New_York")
        val travelled = CalendarOps(store, { here }, { ms("2030-01-07T09:12") })
        fun book(id: String, tag: String, day: String) =
            travelled.run(CalRequest.Book(id, tag, "${day}T10:00", "${day}T11:00", 0, false, "", "", 0, there.id))
        val winter = book("r1", "tag-1", "2030-03-09")
        val summer = book("r2", "tag-2", "2030-03-11")
        assertEquals(listOf(-5 * 3600, -4 * 3600), listOf(winter.utcOffset, summer.utcOffset))
        assertEquals(ms("2030-03-11T10:00", there), store.events.getValue(summer.eventId!!.removePrefix("dev:").toLong()).startMs)
        val moved = travelled.run(
            CalRequest.Move("m1", "tag-1", winter.eventId!!, "2030-03-09T10:00", "2030-03-09T11:00", "2030-03-12T10:00", "2030-03-12T11:00", 0, false, there.id),
        )
        assertEquals(-4 * 3600, moved.utcOffset)
    }

    private fun occurrence(
        start: String,
        end: String,
        eventId: Long = 7,
        availability: Int = 0,
        status: Int = 1,
        self: Int = 0,
        allDay: Boolean = false,
    ) = CalInstance(eventId, ms(start), ms(end), allDay, availability, status, self)

    private fun busy(from: String = "2030-01-07T00:00", to: String = "2030-01-15T00:00", exclude: String = "") =
        ops.run(CalRequest.Busy("b", from, to, exclude))

    private fun book(id: String = "r1", tag: String = "tag-1", start: String = "2030-01-08T10:00", end: String = "2030-01-08T11:00", buffer: Int = 0, force: Boolean = false) =
        ops.run(CalRequest.Book(id, tag, start, end, buffer, force, "Test booking", "Test caller"))

    private fun bookReminded(minutes: Int, tag: String = "tag-1", start: String = "2030-01-08T10:00", end: String = "2030-01-08T11:00") =
        ops.run(CalRequest.Book("m-$tag", tag, start, end, 0, false, "Test booking", "Test caller", minutes))

    @Test
    fun aReminderIsAddedOnlyWhenAsked() {
        assertTrue(book().ok)
        assertTrue(store.reminders.isEmpty())
        assertTrue(bookReminded(30, "tag-2", "2030-01-09T10:00", "2030-01-09T11:00").ok)
        assertEquals(listOf(30), store.reminders.values.toList())
        // Too long or negative is none.
        assertTrue(bookReminded(MAX_REMINDER_MIN + 1, "tag-3", "2030-01-10T10:00", "2030-01-10T11:00").ok)
        assertTrue(bookReminded(-1, "tag-4", "2030-01-11T10:00", "2030-01-11T11:00").ok)
        assertEquals(1, store.reminders.size)
    }

    @Test
    fun aFailedReminderDoesNotFailTheBooking() {
        store.failRemind = true
        val reply = bookReminded(30)
        assertTrue(reply.ok)
        assertEquals("dev:41", reply.eventId)
        assertEquals(1, store.events.size)
    }

    @Test
    fun eachRowOfTheBusyTable() {
        assertTrue(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00")))
        // Tentative, and invited without an answer (3).
        assertTrue(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", status = 0)))
        assertTrue(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", self = 3)))
        assertTrue(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", availability = 2)))
        assertFalse(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", availability = AVAILABILITY_FREE)))
        assertFalse(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", self = ATTENDEE_DECLINED)))
        assertFalse(isBusy(occurrence("2030-01-08T10:00", "2030-01-08T11:00", status = EVENT_CANCELED)))
        assertTrue(isBusy(occurrence("2030-01-08T00:00", "2030-01-09T00:00", allDay = true)))
        assertFalse(isBusy(occurrence("2030-01-08T00:00", "2030-01-09T00:00", allDay = true, availability = AVAILABILITY_FREE)))
    }

    @Test
    fun allDayIsItsUtcDateEastAndWest() {
        val day = occurrence("2030-01-08T00:00", "2030-01-09T00:00", allDay = true)
        val want = listOf(LocalDateTime.parse("2030-01-08T00:00") to LocalDateTime.parse("2030-01-09T00:00"))
        assertEquals(want, localSpans(day, ZoneOffset.ofHours(8)))
        assertEquals(want, localSpans(day, ZoneOffset.ofHours(-8)))
        store.occurrences += day
        for (zone in listOf<ZoneId>(ZoneOffset.ofHours(8), ZoneOffset.ofHours(-8))) {
            val reply = CalendarOps(store, { zone }).run(CalRequest.Busy("b", "2030-01-08T00:00", "2030-01-10T00:00"))
            assertEquals(listOf("2030-01-08T00:00" to "2030-01-09T00:00"), reply.busy)
        }
    }

    @Test
    fun severalDaysAreCutToTheRangeAndJoined() {
        store.occurrences += occurrence("2030-01-05T12:00", "2030-01-08T12:00")
        store.occurrences += occurrence("2030-01-08T12:00", "2030-01-08T13:00", eventId = 8)
        store.occurrences += occurrence("2030-01-14T20:00", "2030-01-17T00:00", eventId = 9)
        val reply = busy()
        assertEquals(
            listOf("2030-01-07T00:00" to "2030-01-08T13:00", "2030-01-14T20:00" to "2030-01-15T00:00"),
            reply.busy,
        )
        assertEquals("2030-01-07T09:12", reply.now)
        assertEquals("Etc/UTC", reply.zone)
    }

    @Test
    fun busyIsInWholeMinutesAndNeverEmptySpans() {
        store.occurrences += occurrence("2030-01-08T10:00:20", "2030-01-08T10:00:50")
        store.occurrences += occurrence("2030-01-08T12:00", "2030-01-08T12:00", eventId = 8)
        store.occurrences += occurrence("2030-01-08T14:00:30", "2030-01-08T15:00:30", eventId = 9)
        assertEquals(
            listOf("2030-01-08T10:00" to "2030-01-08T10:01", "2030-01-08T14:00" to "2030-01-08T15:01"),
            busy().busy,
        )
    }

    @Test
    fun excludedEventAndNoCalendar() {
        store.occurrences += occurrence("2030-01-08T10:00", "2030-01-08T11:00", eventId = 41)
        assertEquals(emptyList<Pair<String, String>>(), busy(exclude = "dev:41").busy)
        store.cals = listOf(cal(1, visible = false, access = 200))
        assertEquals("no_calendar", busy().error)
    }

    @Test
    fun hiddenWriteCalendarIsLookedAtAndTurnedOffOnesAreNot() {
        store.cals = listOf(cal(1), cal(2, visible = false), cal(3), cal(4, visible = false))
        store.picked = 2
        store.off = setOf(3L)
        busy()
        assertEquals(setOf(1L, 2L), store.askedCalendars)
    }

    @Test
    fun whichCalendarIsWritten() {
        val all = listOf(cal(1, access = 200), cal(2), cal(3, primary = true), cal(4, synced = false))
        assertEquals(3L, writeCalendar(all, null)?.id)
        assertEquals(2L, writeCalendar(all, 2)?.id)
        // Picked and gone, or not writable: never another one instead.
        assertNull(writeCalendar(all, 9))
        assertNull(writeCalendar(all, 4))
        store.picked = 9
        assertEquals("no_calendar", book().error)
        store.picked = null
        store.cals = listOf(cal(1, access = 200))
        assertEquals("read_only", book("r2").error)
        assertEquals(0, store.inserts)
    }

    @Test
    fun daylightSaving() {
        val zone = ZoneId.of("America/New_York")
        // 2030-03-10 02:00 does not exist; 2030-11-03 01:00-02:00 happens twice.
        assertNull(instantOf(LocalDateTime.parse("2030-03-10T02:30"), zone))
        val local = CalendarOps(store, { zone })
        val gap = local.run(CalRequest.Book("g", "tag-1", "2030-03-10T02:30", "2030-03-10T03:30", 0, false, "", ""))
        assertEquals("bad_time", gap.error)
        val first = ms("2030-11-03T01:30", zone)
        // The second 01:00-01:15 of the night: one hour after the first.
        val second = ms("2030-11-03T01:00", zone) + 3_600_000L
        store.occurrences += CalInstance(1, second, second + 900_000L, false, 0, 1, 0)
        // 45 minutes from the first 01:30 to the second 01:15.
        store.occurrences += CalInstance(2, first, first + 2_700_000L, false, 0, 1, 0)
        val reply = local.run(CalRequest.Busy("b", "2030-11-03T00:00", "2030-11-04T00:00"))
        // Both passes of the repeated hour count: 01:00-01:15 (second), 01:30-02:00 (first).
        assertEquals(
            listOf("2030-11-03T01:00" to "2030-11-03T01:15", "2030-11-03T01:30" to "2030-11-03T02:00"),
            reply.busy,
        )
    }

    @Test
    fun markNeedsTheWholeTag() {
        assertTrue(hasMark("bageo://appt/tag-1", "", "tag-1"))
        assertTrue(hasMark("", "Test\nBageo ref: tag-1", "tag-1"))
        assertFalse(hasMark("bageo://appt/tag-12", "Bageo ref: tag-12", "tag-1"))
        assertFalse(hasMark("", "Test booking", "tag-1"))
        assertEquals("Test\nBageo ref: tag-1", withRefLine("Test", "tag-1"))
        assertEquals("Test\nBageo ref: tag-1", withRefLine("Test\nBageo ref: tag-1", "tag-1"))
    }

    @Test
    fun bookWritesMarksAndReadsBack() {
        val reply = book()
        assertTrue(reply.ok)
        assertEquals("dev:41", reply.eventId)
        assertEquals("Test caller\nBageo ref: tag-1", store.events.getValue(41).description)
        assertEquals("bageo://appt/tag-1", store.events.getValue(41).appUri)
    }

    @Test
    fun takenWithBufferAndForced() {
        store.occurrences += occurrence("2030-01-08T11:00", "2030-01-08T12:00")
        assertEquals("taken", book(buffer = 15).error)
        assertEquals("taken", book("r2", start = "2030-01-08T10:30", end = "2030-01-08T11:30").error)
        assertEquals(0, store.inserts)
        // Touching is not overlapping.
        assertTrue(book("r3").ok)
        assertTrue(book("r4", tag = "tag-2", buffer = 15, force = true).ok)
    }

    @Test
    fun readBackThatDiffersIsUnverified() {
        store.shiftMs = 60_000L
        val reply = book()
        assertEquals("unverified", reply.error)
        // The event is there, so its id goes along for a later delete; a resend keeps it.
        assertEquals("dev:41", reply.eventId)
        assertEquals("dev:41", ops.replies().single().eventId)
    }

    @Test
    fun aTimeToShowIsReadOrRefused() {
        assertEquals(ms("2030-01-07T09:12"), stampMillis("2030-01-07T09:12", utc))
        for (bad in listOf("", "2030-01-07", "2030-02-30T09:00", "tomorrow", "2030-01-07T09:12Z")) {
            assertNull(stampMillis(bad, utc))
        }
        // Skipped by the clocks: still shown, at the time after the jump.
        val berlin = java.time.ZoneId.of("Europe/Berlin")
        assertEquals(stampMillis("2030-03-31T03:30", berlin), stampMillis("2030-03-31T02:30", berlin))
    }

    @Test
    fun onlyAFailedReadBackCarriesTheId() {
        store.occurrences += occurrence("2030-01-08T10:00", "2030-01-08T11:00")
        assertNull(book().eventId)
    }

    @Test
    fun sameIdAndSameTagNeverWriteASecondEvent() {
        val first = book()
        assertEquals(first, book())
        // A new request id (a retry after a restart): the tag finds the event.
        assertEquals("dev:41", book("r2").eventId)
        assertEquals("changed", book("r3", start = "2030-01-09T10:00", end = "2030-01-09T11:00").error)
        assertEquals(1, store.inserts)
        assertEquals(listOf("r1", "r2", "r3"), ops.replies().map { it.id })
    }

    @Test
    fun onlyTheLastResultsAreReplayedAndBusyIsNotKept() {
        busy()
        for (n in 1..25) book("r$n")
        assertEquals((6..25).map { "r$it" }, ops.replies().map { it.id })
    }

    @Test
    fun moveChangesOnlyItsOwnEventAsItWasWritten() {
        book()
        val move = CalRequest.Move(
            "m1", "tag-1", "dev:41", "2030-01-08T10:00", "2030-01-08T11:00",
            "2030-01-08T10:30", "2030-01-08T11:30", 0, false,
        )
        // Its own old time does not count as taken.
        assertTrue(ops.run(move).ok)
        assertTrue(ops.run(move.copy(id = "m2")).ok)
        assertEquals(1, store.updates)
        val stale = move.copy(id = "m3", start = "2030-01-09T10:00", end = "2030-01-09T11:00")
        assertEquals("changed", ops.run(stale).error)
        assertEquals("changed", ops.run(stale.copy(id = "m4", tag = "tag-2")).error)
        assertEquals("gone", ops.run(stale.copy(id = "m5", eventId = "dev:99")).error)
        assertEquals("bad_request", ops.run(stale.copy(id = "m6", eventId = "41")).error)
        store.shiftMs = 60_000L
        val on = stale.copy(id = "m7", oldStart = "2030-01-08T10:30", oldEnd = "2030-01-08T11:30")
        val moved = ops.run(on)
        assertEquals("unverified", moved.error)
        assertEquals("dev:41", moved.eventId)
    }

    @Test
    fun cancelReadsBackTheDelete() {
        book()
        val cancel = CalRequest.Cancel("c1", "tag-1", "dev:41", "2030-01-08T10:00", "2030-01-08T11:00")
        store.failDelete = true
        val kept = ops.run(cancel)
        assertEquals("unverified", kept.error)
        assertEquals("dev:41", kept.eventId)
        store.failDelete = false
        // Not marked by Bageo any more: left alone.
        val marked = store.events.getValue(41)
        store.events[41] = marked.copy(appUri = "", description = "Test")
        assertEquals("changed", ops.run(cancel).error)
        store.events[41] = marked
        val done = ops.run(cancel)
        assertTrue(done.ok)
        assertEquals(done, ops.run(cancel))
        assertEquals("gone", ops.run(cancel.copy(id = "c2")).error)
    }

    @Test
    fun describeChangesOnlyTheDescriptionOfItsOwnEvent() {
        book()
        val written = store.events.getValue(41)
        val describe = CalRequest.Describe("d1", "tag-1", "dev:41", "Test caller\nPeople: 4")
        val done = ops.run(describe)
        assertTrue(done.ok)
        assertEquals("dev:41", done.eventId)
        val described = written.copy(description = "Test caller\nPeople: 4\nBageo ref: tag-1")
        assertEquals(described, store.events.getValue(41))
        // Its mark stays, so it can still be moved, found and cancelled.
        assertTrue(hasMark("", store.events.getValue(41).description, "tag-1"))
        // Moved by the owner meanwhile: still its own, and the time is left alone.
        store.events[41] = described.copy(startMs = described.startMs + 60_000L, endMs = described.endMs + 60_000L)
        assertTrue(ops.run(describe.copy(id = "d2", description = "Test caller")).ok)
        assertEquals(described.startMs + 60_000L, store.events.getValue(41).startMs)
        assertEquals(0, store.updates)
        // Not kept to be sent again: another one says it all.
        assertEquals(listOf("r1"), ops.replies().map { it.id })
    }

    @Test
    fun describeIsRefusedForAnythingElseAndReadBack() {
        book()
        val describe = CalRequest.Describe("d1", "tag-1", "dev:41", "Test caller\nPeople: 4")
        assertEquals("changed", ops.run(describe.copy(tag = "tag-2")).error)
        assertEquals("gone", ops.run(describe.copy(eventId = "dev:99")).error)
        assertEquals("bad_request", ops.run(describe.copy(eventId = "41")).error)
        assertEquals("bad_request", ops.run(describe.copy(tag = "a%b")).error)
        val marked = store.events.getValue(41)
        // Not marked by Bageo any more: left alone.
        store.events[41] = marked.copy(appUri = "", description = "Test")
        assertEquals("changed", ops.run(describe).error)
        assertEquals("Test", store.events.getValue(41).description)
        store.events[41] = marked
        store.granted = CalAccess(unlocked = true, read = true, write = false)
        assertEquals("read_only", ops.run(describe).error)
        store.granted = CalAccess(unlocked = true, read = true, write = true)
        store.failDescribe = true
        assertEquals("unverified", ops.run(describe).error)
        store.events[41] = marked.copy(deleted = true)
        assertEquals("gone", ops.run(describe).error)
    }

    @Test
    fun statusNeverCallsUnreadableDeleted() {
        book()
        val item = CalItem("tag-1", "dev:41", "2030-01-08T10:00", "2030-01-08T11:00")
        fun state(i: CalItem = item) = ops.run(CalRequest.Status("s", listOf(i))).items!!.single()
        assertEquals("same", state().state)
        val moved = state(item.copy(start = "2030-01-08T09:00", end = "2030-01-08T10:00"))
        assertEquals("moved" to "2030-01-08T10:00", moved.state to moved.start)
        assertEquals("unknown", state(item.copy(tag = "tag-2")).state)
        // The id is gone but the mark is elsewhere (a re-sync).
        assertEquals("unknown", state(item.copy(eventId = "dev:99")).state)
        store.failRead = true
        assertEquals("unknown", state().state)
        store.failRead = false
        store.events[41] = store.events.getValue(41).copy(deleted = true)
        assertEquals("deleted", state().state)
        store.cals = emptyList()
        assertEquals("no_calendar", ops.run(CalRequest.Status("s", listOf(item))).error)
    }

    @Test
    fun permissionsLockAndBadInput() {
        store.granted = CalAccess(unlocked = true, read = true, write = false)
        assertEquals("read_only", book().error)
        assertTrue(busy().ok)
        store.granted = CalAccess(unlocked = true, read = false, write = true)
        assertEquals("no_permission", busy().error)
        store.granted = CalAccess(unlocked = false, read = true, write = true)
        assertEquals("locked", busy().error)
        store.granted = CalAccess(unlocked = true, read = true, write = true)
        assertEquals("bad_time", busy("2030-01-08T00:00", "2030-01-08T00:00").error)
        assertEquals("bad_time", busy("2030-02-30T00:00").error)
        assertEquals("bad_request", book(tag = "a%b").error)
        assertEquals("bad_request", ops.run(CalRequest.Invalid("x")).error)
        // A failed write is run again when its id comes back.
        assertTrue(book("r1").ok)
    }

    private val item = CalItem("tag-1", "dev:41", "2030-01-08T10:00", "2030-01-08T11:00")

    private fun status(i: CalItem = item) = ops.run(CalRequest.Status("s", listOf(i)))

    @Test
    fun timesEndingWhereTheyStartAreUnknownNotMoved() {
        book()
        val event = store.events.getValue(41)
        store.events[41] = event.copy(endMs = event.startMs)
        assertEquals("unknown", status().items!!.single().state)
        // Seconds apart is the same minute on the wire.
        store.events[41] = event.copy(endMs = event.startMs + 30_000L)
        assertEquals("unknown", status().items!!.single().state)
    }

    @Test
    fun aMissingRowIsDeletedOnlyWhileItsCalendarIsThere() {
        store.cals = listOf(cal(1, primary = true), cal(2))
        store.picked = 1
        book()
        store.events.remove(41)
        assertEquals("deleted", status().items!!.single().state)
        store.cals = listOf(cal(2))
        assertEquals("no_calendar", status().error)
        // None picked: the default one it went into is gone.
        store.picked = null
        assertEquals("unknown", status().items!!.single().state)
        // Never seen by this phone.
        store.cals = listOf(cal(1), cal(2))
        store.seenIn.clear()
        assertEquals("unknown", status().items!!.single().state)
    }

    @Test
    fun eventIdsHaveUpToNineteenDigits() {
        assertEquals(Long.MAX_VALUE, parseEventId("dev:${Long.MAX_VALUE}"))
        assertEquals(1_000_000_000_000_000_000L, parseEventId("dev:1000000000000000000"))
        assertNull(parseEventId("dev:9999999999999999999"))
        assertNull(parseEventId("dev:00000000000000000001"))
        assertNull(parseEventId("dev:"))
    }

    @Test
    fun capabilityComesFromTheLastLook() {
        val capability = CalendarCapability()
        var queries = 0
        var found = true
        fun refresh(read: Boolean = true, write: Boolean = true) = capability.refresh(read, write) {
            queries++
            found
        }
        // Before the first look: never more than is so, and asking does not look.
        assertEquals(CAL_READ, capability.report(read = true, write = true))
        assertEquals(CAL_NONE, capability.current(read = false, write = false))
        assertEquals(0, queries)
        assertTrue(refresh())
        assertEquals(CAL_RW, capability.report(read = true, write = true))
        assertEquals(CAL_RW, capability.current(read = true, write = true))
        assertEquals(1, queries)
        assertFalse(refresh())
        // A permission taken away shows at once, before any look.
        assertEquals(CAL_READ, capability.current(read = true, write = false))
        assertEquals(CAL_NONE, capability.current(read = false, write = true))
        // Without both permissions nothing is looked at.
        assertTrue(refresh(read = false))
        assertEquals(2, queries)
        assertEquals(CAL_NONE, capability.report(read = false, write = true))
        assertFalse(refresh(read = false))
        assertEquals(CAL_READ, capability.current(read = true, write = true))
        // The calendar to write into went away.
        assertTrue(refresh())
        capability.report(read = true, write = true)
        found = false
        assertTrue(refresh())
        assertEquals(CAL_READ, capability.report(read = true, write = true))
    }

    @Test
    fun theFirstLookIsSentAfterTheHelloEvenWhenItChangesNothing() {
        val capability = CalendarCapability()
        assertEquals(CAL_READ, capability.report(read = true, write = true))
        assertTrue(capability.refresh(read = true, write = true) { false })
        assertFalse(capability.refresh(read = true, write = true) { false })
    }

    @Test
    fun accountHintIsMasked() {
        assertEquals("te***@example.com", maskAccount("tester@example.com"))
        assertEquals("a***@example.com", maskAccount("ab@example.com"))
        assertEquals("***", maskAccount("a"))
    }
}
