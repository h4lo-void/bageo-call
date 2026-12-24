// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.Manifest
import android.content.BroadcastReceiver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import android.os.SystemClock
import android.os.UserManager
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.CalendarContract.Reminders
import android.util.Log
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.time.ZoneId
import java.util.concurrent.Executors

/**
 * The phone's own calendar for Bageo (`calendar_request` on the control connection, answered
 * with `calendar_result`) and for the app's page. The rules are [CalendarOps]; this is the
 * provider and the JSON. Requests run one at a time on one background thread. Logs carry the
 * operation, counts, time taken and error code only: no titles, calendar names or busy times.
 */
object PhoneCalendar {
    private const val TAG = "PhoneCalendar"

    private val executor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "bageo-calendar").apply { isDaemon = true }
    }
    private var ops: CalendarOps? = null
    private val capability = CalendarCapability()
    private var waitingForUnlock = false

    fun canRead(ctx: Context): Boolean = granted(ctx, Manifest.permission.READ_CALENDAR)

    fun canWrite(ctx: Context): Boolean = granted(ctx, Manifest.permission.WRITE_CALENDAR)

    private fun granted(ctx: Context, permission: String): Boolean =
        ContextCompat.checkSelfPermission(ctx, permission) == PackageManager.PERMISSION_GRANTED

    private fun unlocked(ctx: Context): Boolean =
        ctx.getSystemService(UserManager::class.java)?.isUserUnlocked != false

    /** `rw`, `r` or `none` from the permissions and the last look. Any thread, no query. */
    fun capability(ctx: Context): String = capability.current(canRead(ctx), canWrite(ctx))

    /** [capability] for the hello and `status`, noted as what the agent was told. */
    fun report(ctx: Context): String? = capability.report(canRead(ctx), canWrite(ctx))

    /** Look at the calendars on the calendar thread; [changed] when the agent should be told. */
    fun refresh(ctx: Context, changed: () -> Unit) {
        val app = ctx.applicationContext
        executor.execute {
            val tell = capability.refresh(canRead(app), canWrite(app)) { lookForWriteCalendar(app) }
            if (tell) changed()
        }
    }

    private fun lookForWriteCalendar(ctx: Context): Boolean? {
        // Before the first unlock the calendars cannot be listed: look again after it.
        if (!unlocked(ctx)) {
            waitForUnlock(ctx)
            return null
        }
        return try {
            val store = Store(ctx)
            writeCalendar(store.calendars(), store.chosenWrite()) != null
        } catch (e: Exception) {
            Log.w(TAG, "calendar capability: ${e.javaClass.simpleName}")
            false
        }
    }

    private fun waitForUnlock(ctx: Context) {
        if (waitingForUnlock) return
        waitingForUnlock = true
        ContextCompat.registerReceiver(
            ctx,
            object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) = CallAudioService.onCalendarAccessChanged()
            },
            IntentFilter(Intent.ACTION_USER_UNLOCKED),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    /** A `calendar_request`; [reply] gets the `calendar_result` on the calendar thread. */
    fun handle(ctx: Context, obj: JSONObject, reply: (JSONObject) -> Unit) {
        val app = ctx.applicationContext
        executor.execute {
            val started = SystemClock.elapsedRealtime()
            val request = parse(obj)
            val result = opsFor(app).run(request)
            Log.i(
                TAG,
                "calendar ${request.javaClass.simpleName} " +
                    "count=${result.busy?.size ?: result.items?.size ?: 0} " +
                    "ms=${SystemClock.elapsedRealtime() - started} error=${result.error ?: "-"}",
            )
            send(reply, result)
        }
    }

    /** The control connection is back: send the kept `book` / `move` / `cancel` results again. */
    fun replay(reply: (JSONObject) -> Unit) {
        executor.execute {
            val kept = ops?.replies().orEmpty()
            if (kept.isEmpty()) return@execute
            Log.i(TAG, "calendar: replaying ${kept.size} result(s) after reconnect")
            for (r in kept) send(reply, r)
        }
    }

    private fun opsFor(ctx: Context): CalendarOps = ops ?: CalendarOps(Store(ctx)).also { ops = it }

    private fun send(reply: (JSONObject) -> Unit, result: CalReply) {
        try {
            reply(encode(result))
        } catch (e: Exception) {
            Log.w(TAG, "calendar_result not sent: ${e.javaClass.simpleName}")
        }
    }

    private fun parse(o: JSONObject): CalRequest {
        val id = o.optString("id")
        return try {
            when (o.optString("op")) {
                "busy" -> CalRequest.Busy(id, o.getString("from"), o.getString("to"), o.optString("exclude"))
                "book" -> CalRequest.Book(
                    id,
                    tag = o.getString("tag"),
                    start = o.getString("start"),
                    end = o.getString("end"),
                    buffer = o.optInt("buffer", 0),
                    force = o.optBoolean("force", false),
                    title = o.optString("title"),
                    description = o.optString("description"),
                    reminderMinutes = o.optInt("reminder_minutes", 0),
                    zone = o.optString("zone"),
                )
                "move" -> CalRequest.Move(
                    id,
                    tag = o.getString("tag"),
                    eventId = o.getString("event_id"),
                    oldStart = o.getString("old_start"),
                    oldEnd = o.getString("old_end"),
                    start = o.getString("start"),
                    end = o.getString("end"),
                    buffer = o.optInt("buffer", 0),
                    force = o.optBoolean("force", false),
                    zone = o.optString("zone"),
                    newZone = o.optString("new_zone"),
                )
                "cancel" -> CalRequest.Cancel(
                    id,
                    tag = o.getString("tag"),
                    eventId = o.getString("event_id"),
                    start = o.getString("start"),
                    end = o.getString("end"),
                    zone = o.optString("zone"),
                )
                "describe" -> CalRequest.Describe(
                    id,
                    tag = o.getString("tag"),
                    eventId = o.getString("event_id"),
                    description = o.getString("description"),
                )
                "status" -> {
                    val arr = o.getJSONArray("items")
                    CalRequest.Status(
                        id,
                        (0 until minOf(arr.length(), MAX_STATUS_ITEMS)).map { k ->
                            val item = arr.getJSONObject(k)
                            CalItem(
                                item.optString("tag"),
                                item.optString("event_id"),
                                item.optString("start"),
                                item.optString("end"),
                                item.optString("zone"),
                            )
                        },
                    )
                }
                else -> CalRequest.Invalid(id)
            }
        } catch (_: Exception) {
            CalRequest.Invalid(id)
        }
    }

    private fun encode(r: CalReply): JSONObject {
        val o = JSONObject().put("type", "calendar_result").put("id", r.id).put("ok", r.ok)
        r.error?.let { o.put("error", it) }
        r.busy?.let { busy ->
            o.put("busy", JSONArray().also { a -> busy.forEach { a.put(JSONArray().put(it.first).put(it.second)) } })
        }
        r.eventId?.let { o.put("event_id", it) }
        r.now?.let { o.put("now", it) }
        r.zone?.let { o.put("zone", it) }
        r.utcOffset?.let { o.put("utc_offset", it) }
        r.items?.let { items ->
            o.put(
                "items",
                JSONArray().also { a ->
                    items.forEach {
                        a.put(
                            JSONObject()
                                .put("tag", it.tag)
                                .put("event_id", it.eventId)
                                .put("state", it.state)
                                .put("start", it.start)
                                .put("end", it.end)
                                .put("zone", it.zone)
                                .putOpt("utc_offset", it.utcOffset),
                        )
                    }
                },
            )
        }
        return o
    }

    /**
     * The calendars for the page: those shown on the phone and those Bageo can write into.
     * `{ok, calendars:[{id,name,account?,writable,shown,watched,write}], chosen_id, write_id,
     * write_missing}`, or `{ok:false, error}`. Call off the main thread.
     */
    fun calendarsJson(ctx: Context): JSONObject {
        fun failed(code: String) = JSONObject().put("ok", false).put("error", code)
        if (!canRead(ctx)) return failed("no_permission")
        if (!unlocked(ctx)) return failed("locked")
        return try {
            val store = Store(ctx)
            val all = store.calendars()
            val excluded = store.excluded()
            val chosen = store.chosenWrite()
            val write = writeCalendar(all, chosen)
            val watched = watchedCalendars(all, excluded, write?.id)
            val listed = all.filter { it.visible || it.writable }
            val names = listed.groupingBy { it.name }.eachCount()
            val arr = JSONArray()
            for (c in listed) {
                val item = JSONObject()
                    .put("id", c.id.toString())
                    .put("name", c.name)
                    .put("writable", c.writable)
                    .put("shown", c.visible)
                    .put("watched", c.id in watched)
                    .put("write", c.id == write?.id)
                if ((names[c.name] ?: 0) > 1) item.put("account", maskAccount(c.account))
                arr.put(item)
            }
            JSONObject()
                .put("ok", true)
                .put("calendars", arr)
                .put("chosen_id", chosen?.toString().orEmpty())
                .put("write_id", write?.id?.toString().orEmpty())
                .put("write_missing", chosen != null && write == null)
        } catch (_: SecurityException) {
            failed("no_permission")
        } catch (e: Exception) {
            Log.w(TAG, "calendar list: ${e.javaClass.simpleName}")
            failed("provider_error")
        }
    }

    /** Pick the calendar to write into ("" = none picked). False when it cannot be written. */
    fun setWriteCalendar(ctx: Context, id: String): Boolean {
        if (id.isEmpty()) {
            Prefs.setCalendarWrite(ctx, null)
            return true
        }
        val n = id.toLongOrNull() ?: return false
        return try {
            if (!canRead(ctx) || Store(ctx).calendars().none { it.id == n && it.writable }) return false
            Prefs.setCalendarWrite(ctx, n)
            true
        } catch (_: Exception) {
            false
        }
    }

    /** The calendars not looked at, as a JSON array of ids. False when it cannot be read. */
    fun setExcludedCalendars(ctx: Context, json: String): Boolean = try {
        val arr = JSONArray(json)
        Prefs.setCalendarExcluded(ctx, (0 until arr.length()).map { arr.getString(it).toLong() }.toSet())
        true
    } catch (_: Exception) {
        false
    }

    /** Show one event Bageo wrote in the phone's calendar app: `ok`, `bad_request` or `no_app`. */
    fun openEvent(ctx: Context, eventId: String): String {
        val n = parseEventId(eventId) ?: return "bad_request"
        val event = try {
            if (canRead(ctx)) Store(ctx).event(n) else null
        } catch (e: Exception) {
            Log.w(TAG, "calendar event: ${e.javaClass.simpleName}")
            null
        }
        if (!isOwnEvent(event, n in Prefs.calendarEvents(ctx))) return "bad_request"
        val intent = Intent(Intent.ACTION_VIEW, ContentUris.withAppendedId(Events.CONTENT_URI, n))
        // Some calendar apps show a wrong date without these.
        event?.let {
            intent.putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, it.startMs)
            intent.putExtra(CalendarContract.EXTRA_EVENT_END_TIME, it.endMs)
        }
        return start(ctx, intent)
    }

    /** The calendar app at a day and time: `ok`, `bad_request` or `no_app`. */
    fun openAt(ctx: Context, stamp: String): String {
        val at = stampMillis(stamp, ZoneId.systemDefault()) ?: return "bad_request"
        val uri = CalendarContract.CONTENT_URI.buildUpon().appendPath("time").also { ContentUris.appendId(it, at) }
        return start(ctx, Intent(Intent.ACTION_VIEW, uri.build()))
    }

    /** The calendar app's own "new event", an hour from [stamp]; nothing is written by Bageo. */
    fun newEvent(ctx: Context, stamp: String): String {
        val at = stampMillis(stamp, ZoneId.systemDefault()) ?: return "bad_request"
        return start(
            ctx,
            Intent(Intent.ACTION_INSERT, Events.CONTENT_URI)
                .putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, at)
                .putExtra(CalendarContract.EXTRA_EVENT_END_TIME, at + HOUR_MS),
        )
    }

    private fun start(ctx: Context, intent: Intent): String = try {
        ctx.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        "ok"
    } catch (_: Exception) {
        "no_app"
    }

    private const val HOUR_MS = 3_600_000L
    private const val MAX_STATUS_ITEMS = 200

    private class Store(private val ctx: Context) : CalendarStore {
        override fun access() = CalAccess(unlocked(ctx), canRead(ctx), canWrite(ctx))

        override fun chosenWrite(): Long? = Prefs.calendarWrite(ctx)

        override fun excluded(): Set<Long> = Prefs.calendarExcluded(ctx)

        override fun calendarOf(eventId: Long): Long? = Prefs.calendarEvents(ctx)[eventId]

        override fun rememberCalendar(eventId: Long, calendarId: Long) =
            Prefs.rememberCalendarEvent(ctx, eventId, calendarId)

        private fun <T> rows(
            uri: Uri,
            projection: Array<String>,
            selection: String?,
            args: Array<String>?,
            order: String?,
            read: (Cursor) -> T,
        ): List<T> {
            val cursor = ctx.contentResolver.query(uri, projection, selection, args, order)
                ?: throw IllegalStateException("no cursor")
            return cursor.use { c ->
                val out = ArrayList<T>(c.count)
                while (c.moveToNext()) out.add(read(c))
                out
            }
        }

        override fun calendars(): List<CalInfo> = rows(
            Calendars.CONTENT_URI,
            arrayOf(
                Calendars._ID,
                Calendars.CALENDAR_DISPLAY_NAME,
                Calendars.ACCOUNT_NAME,
                Calendars.CALENDAR_ACCESS_LEVEL,
                Calendars.VISIBLE,
                Calendars.SYNC_EVENTS,
                Calendars.IS_PRIMARY,
            ),
            null,
            null,
            "${Calendars._ID} ASC",
        ) {
            CalInfo(
                id = it.getLong(0),
                name = it.getString(1).orEmpty(),
                account = it.getString(2).orEmpty(),
                accessLevel = it.getInt(3),
                visible = it.getInt(4) == 1,
                synced = it.getInt(5) == 1,
                primary = it.getInt(6) == 1,
            )
        }

        // Not Instances.query(): that one leaves out hidden calendars, the written one included.
        override fun instances(calendarIds: Set<Long>, beginMs: Long, endMs: Long): List<CalInstance> {
            val uri = Instances.CONTENT_URI.buildUpon().also {
                ContentUris.appendId(it, beginMs)
                ContentUris.appendId(it, endMs)
            }.build()
            return rows(
                uri,
                arrayOf(
                    Instances.EVENT_ID,
                    Instances.BEGIN,
                    Instances.END,
                    Instances.ALL_DAY,
                    Instances.AVAILABILITY,
                    Instances.STATUS,
                    Instances.SELF_ATTENDEE_STATUS,
                ),
                "${Instances.CALENDAR_ID} IN (${calendarIds.joinToString(",")})",
                null,
                null,
            ) {
                CalInstance(
                    eventId = it.getLong(0),
                    beginMs = it.getLong(1),
                    endMs = it.getLong(2),
                    allDay = it.getInt(3) == 1,
                    availability = it.getInt(4),
                    // No status is a tentative one (0), not a cancelled one.
                    status = it.getInt(5),
                    selfStatus = it.getInt(6),
                )
            }
        }

        private fun events(uri: Uri, selection: String?, args: Array<String>?): List<CalEvent> = rows(
            uri,
            arrayOf(
                Events._ID,
                Events.DTSTART,
                Events.DTEND,
                Events.DESCRIPTION,
                Events.CUSTOM_APP_URI,
                Events.DELETED,
                Events.ALL_DAY,
                Events.RRULE,
                Events.CALENDAR_ID,
                Events.EVENT_TIMEZONE,
            ),
            selection,
            args,
            null,
        ) {
            CalEvent(
                id = it.getLong(0),
                startMs = it.getLong(1),
                endMs = it.getLong(2),
                description = it.getString(3).orEmpty(),
                appUri = it.getString(4).orEmpty(),
                deleted = it.getInt(5) == 1,
                allDay = it.getInt(6) == 1,
                recurring = !it.getString(7).isNullOrEmpty(),
                calendarId = it.getLong(8),
                zone = it.getString(9).orEmpty(),
            )
        }

        override fun event(id: Long): CalEvent? =
            events(ContentUris.withAppendedId(Events.CONTENT_URI, id), null, null).firstOrNull()

        override fun findByTag(tag: String): List<CalEvent> = events(
            Events.CONTENT_URI,
            "${Events.DELETED}=0 AND (${Events.CUSTOM_APP_URI}=? OR ${Events.DESCRIPTION} LIKE ?)",
            arrayOf(appUri(tag), "%${refLine(tag)}%"),
        ).filter { hasMark(it.appUri, it.description, tag) }

        override fun insert(event: CalNewEvent): Long? {
            val values = ContentValues().apply {
                put(Events.CALENDAR_ID, event.calendarId)
                put(Events.DTSTART, event.startMs)
                put(Events.DTEND, event.endMs)
                put(Events.EVENT_TIMEZONE, event.zone)
                put(Events.TITLE, event.title)
                put(Events.DESCRIPTION, event.description)
                put(Events.AVAILABILITY, Events.AVAILABILITY_BUSY)
                put(Events.CUSTOM_APP_PACKAGE, ctx.packageName)
                put(Events.CUSTOM_APP_URI, event.appUri)
            }
            val uri = ctx.contentResolver.insert(Events.CONTENT_URI, values) ?: return null
            return ContentUris.parseId(uri).takeIf { it > 0 }
        }

        override fun update(id: Long, startMs: Long, endMs: Long, zone: String) {
            val values = ContentValues().apply {
                put(Events.DTSTART, startMs)
                put(Events.DTEND, endMs)
                put(Events.EVENT_TIMEZONE, zone)
            }
            ctx.contentResolver.update(ContentUris.withAppendedId(Events.CONTENT_URI, id), values, null, null)
        }

        override fun describe(id: Long, description: String) {
            val values = ContentValues().apply { put(Events.DESCRIPTION, description) }
            ctx.contentResolver.update(ContentUris.withAppendedId(Events.CONTENT_URI, id), values, null, null)
        }

        override fun delete(id: Long) {
            ctx.contentResolver.delete(ContentUris.withAppendedId(Events.CONTENT_URI, id), null, null)
        }

        override fun remind(id: Long, minutes: Int) {
            val values = ContentValues().apply {
                put(Reminders.EVENT_ID, id)
                put(Reminders.MINUTES, minutes)
                put(Reminders.METHOD, Reminders.METHOD_ALERT)
            }
            ctx.contentResolver.insert(Reminders.CONTENT_URI, values) ?: Log.w(TAG, "calendar reminder not added")
        }
    }
}
