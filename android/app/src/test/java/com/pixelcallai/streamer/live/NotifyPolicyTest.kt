// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NotifyPolicyTest {
    @Test
    fun summary_retries_match_only_the_same_call_and_kind() {
        val tag = LocalNotices.summaryTag(NotifyEvent.SUMMARY, "demo-a")
        assertTrue(tag != null && !tag.contains("demo-a"))
        assertEquals(tag, LocalNotices.summaryTag(NotifyEvent.SUMMARY, "demo-a"))
        assertNotEquals(tag, LocalNotices.summaryTag(NotifyEvent.SUMMARY, "demo-b"))
        assertNotEquals(tag, LocalNotices.summaryTag(NotifyEvent.SCAM, "demo-a"))
        assertNull(LocalNotices.summaryTag(NotifyEvent.SUMMARY, " "))
        assertNull(LocalNotices.summaryTag(NotifyEvent.AI_QUESTION, "demo-a"))
    }

    @Test
    fun replaced_summary_channel_waits_until_its_last_notice_is_gone() {
        val kv = MemoryNotifyKv()
        val old = NotifyRules.channelId(NotifyEvent.SUMMARY, "demo", 1)
        NotifyRules.setLegacyLeft(kv, listOf(old))
        assertEquals(emptyList<String>() to listOf(old), NotifyRules.legacyPurgePlan(kv, null))
        assertEquals(emptyList<String>() to listOf(old), NotifyRules.legacyPurgePlan(kv, setOf(old)))
        assertEquals(listOf(old) to emptyList<String>(), NotifyRules.legacyPurgePlan(kv, emptySet()))
    }

    private fun event(kv: NotifyKv, e: NotifyEvent) = NotifySettingsStore.event(kv, e)

    @Test
    fun defaults_match_the_settings_table_with_section_12_applied() {
        val s = NotifySettingsStore.load(MemoryNotifyKv())
        fun check(e: NotifyEvent, style: String, sound: Boolean, vibrate: Boolean, lock: String) {
            assertEquals(EventSetting(true, style, sound, vibrate, lock), s.events.getValue(e))
        }
        check(NotifyEvent.AI_LIVE, "float", false, false, "system")
        check(NotifyEvent.IMPORTANT_CALL, "full", true, true, "full")
        check(NotifyEvent.URGENT, "full", true, true, "full")
        check(NotifyEvent.SCAM, "tray", false, false, "system")
        check(NotifyEvent.SUMMARY, "tray", true, false, "system")
        check(NotifyEvent.ERRAND_RESULT, "banner", true, false, "system")
        check(NotifyEvent.AI_QUESTION, "banner", true, true, "system")
        check(NotifyEvent.REMINDER, "tray", true, false, "system")
        assertEquals(8, s.events.size)
        assertEquals("auto", s.liveTranslate)
        assertEquals("auto", s.vendorIsland)
        assertFalse(s.ringPreviewOn)
        assertEquals(6, s.ringPreviewSecs)
    }

    @Test
    fun style_and_sound_map_to_importance() {
        for (style in listOf("full", "float", "banner")) {
            assertEquals(NotifyRules.IMPORTANCE_HIGH, NotifyRules.importanceFor(style, true))
            assertEquals(NotifyRules.IMPORTANCE_HIGH, NotifyRules.importanceFor(style, false))
        }
        assertEquals(NotifyRules.IMPORTANCE_DEFAULT, NotifyRules.importanceFor("tray", true))
        assertEquals(NotifyRules.IMPORTANCE_LOW, NotifyRules.importanceFor("tray", false))
        assertEquals(4, NotifyRules.IMPORTANCE_HIGH)
        assertEquals(3, NotifyRules.IMPORTANCE_DEFAULT)
        assertEquals(2, NotifyRules.IMPORTANCE_LOW)
    }

    @Test
    fun a_tray_channel_that_only_vibrates_is_not_low_because_low_never_vibrates() {
        assertEquals(NotifyRules.IMPORTANCE_DEFAULT, NotifyRules.importanceFor("tray", false, true))
        assertEquals(NotifyRules.IMPORTANCE_DEFAULT, NotifyRules.importanceFor("tray", true, true))
        assertEquals(NotifyRules.IMPORTANCE_LOW, NotifyRules.importanceFor("tray", false, false))
        val spec = NotifyRules.specFor(EventSetting(true, "tray", sound = false, vibrate = true, lock = "system"))
        assertEquals(NotifyRules.IMPORTANCE_DEFAULT, spec.importance)
    }

    @Test
    fun a_drawn_float_card_leaves_a_quiet_copy_and_the_app_plays_what_is_set() {
        for (sound in listOf(true, false)) {
            for (vibrate in listOf(true, false)) {
                val d = NotifyRules.localDelivery(sound, vibrate, cardDrawn = true)
                assertTrue(d.quietCopy)
                assertEquals(sound, d.appSound)
                assertEquals(vibrate, d.appVibrate)
                assertEquals(
                    NotifyRules.LocalDelivery(quietCopy = false, appSound = false, appVibrate = false),
                    NotifyRules.localDelivery(sound, vibrate, cardDrawn = false),
                )
            }
        }
    }

    @Test
    fun the_apps_own_alert_follows_the_ringer_and_do_not_disturb() {
        val all = NotifyRules.INTERRUPTION_FILTER_ALL
        assertEquals(NotifyRules.AppAlertPlan(true, true), NotifyRules.appAlertPlan(true, true, NotifyRules.RINGER_NORMAL, all))
        assertEquals(NotifyRules.AppAlertPlan(false, true), NotifyRules.appAlertPlan(true, true, 1, all))
        assertEquals(NotifyRules.AppAlertPlan(false, false), NotifyRules.appAlertPlan(true, true, NotifyRules.RINGER_SILENT, all))
        assertEquals(NotifyRules.AppAlertPlan(true, false), NotifyRules.appAlertPlan(true, false, NotifyRules.RINGER_NORMAL, all))
        assertEquals(NotifyRules.AppAlertPlan(false, true), NotifyRules.appAlertPlan(false, true, NotifyRules.RINGER_NORMAL, all))
        for (filter in listOf(2, 3, 4)) {
            assertEquals(NotifyRules.AppAlertPlan(false, false), NotifyRules.appAlertPlan(true, true, NotifyRules.RINGER_NORMAL, filter))
        }
    }

    @Test
    fun a_full_screen_intent_only_for_style_full_with_the_permission() {
        assertTrue(NotifyRules.keepFullScreen("full", true))
        assertFalse(NotifyRules.keepFullScreen("full", false))
        for (style in listOf("float", "banner", "tray")) assertFalse(style, NotifyRules.keepFullScreen(style, true))
    }

    @Test
    fun channel_hash_is_stable_and_the_id_carries_the_counter() {
        assertEquals("b10f24", NotifyRules.channelHash("tray", true, false, "system"))
        assertEquals("46c676", NotifyRules.channelHash("float", false, false, "system"))
        assertEquals("2201fb", NotifyRules.channelHash("full", true, true, "full"))
        assertEquals("4fc447", NotifyRules.channelHash("banner", true, true, "hidden"))
        assertEquals(NotifyRules.channelHash("tray", true, false, "system"), NotifyRules.channelHash("tray", true, false, "system"))
        assertNotEquals(NotifyRules.channelHash("tray", true, false, "system"), NotifyRules.channelHash("tray", false, false, "system"))
        assertNotEquals(NotifyRules.channelHash("tray", true, false, "system"), NotifyRules.channelHash("tray", true, false, "hidden"))
        assertEquals("bageo_summary_b10f24_v1", NotifyRules.channelId(NotifyEvent.SUMMARY, "b10f24", 1))
        assertEquals("bageo_ai_live_46c676_v3", NotifyRules.channelId(NotifyEvent.AI_LIVE, "46c676", 3))
    }

    @Test
    fun old_summary_switch_off_becomes_summary_off_once() {
        val kv = MemoryNotifyKv()
        assertFalse(NotifySettingsStore.migrateLegacy(kv, null))
        assertTrue(event(kv, NotifyEvent.SUMMARY).on)
        assertTrue(NotifySettingsStore.migrateLegacy(kv, false))
        assertFalse(event(kv, NotifyEvent.SUMMARY).on)
        assertTrue(event(kv, NotifyEvent.AI_LIVE).on)
        assertTrue(NotifySettingsStore.set(kv, "summary", "on", "true"))
        assertFalse(NotifySettingsStore.migrateLegacy(kv, false))
        assertTrue(event(kv, NotifyEvent.SUMMARY).on)
    }

    @Test
    fun old_summary_switch_on_changes_nothing() {
        val kv = MemoryNotifyKv()
        assertTrue(NotifySettingsStore.migrateLegacy(kv, true))
        assertTrue(event(kv, NotifyEvent.SUMMARY).on)
        assertNull(kv.get("n.summary.on"))
    }

    @Test
    fun the_old_summary_switch_is_carried_over_only_once() {
        val kv = MemoryNotifyKv()
        assertFalse(NotifySettingsStore.isMigrated(kv))
        // Not readable yet (before the first unlock): tried again later.
        NotifySettingsStore.migrateLegacy(kv, null)
        assertFalse(NotifySettingsStore.isMigrated(kv))
        NotifySettingsStore.migrateLegacy(kv, false)
        assertTrue(NotifySettingsStore.isMigrated(kv))
        // The page's switch now writes summary.on; a stale old value never comes back over it.
        assertTrue(NotifySettingsStore.set(kv, "summary", "on", "true"))
        NotifySettingsStore.migrateLegacy(kv, false)
        assertTrue(event(kv, NotifyEvent.SUMMARY).on)
        assertTrue(NotifySettingsStore.set(kv, "summary", "on", "false"))
        NotifySettingsStore.migrateLegacy(kv, true)
        assertFalse(event(kv, NotifyEvent.SUMMARY).on)
    }

    @Test
    fun a_change_during_a_call_keeps_the_ai_live_channel_until_the_call_ends() {
        val kv = MemoryNotifyKv()
        val first = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), false, false)
        assertTrue(first.create)
        assertEquals("bageo_ai_live_46c676_v1", first.id)

        assertTrue(NotifySettingsStore.set(kv, "ai_live", "style", "banner"))
        assertTrue(NotifySettingsStore.set(kv, "ai_live", "sound", "on"))
        val during = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), true, true)
        assertTrue(during.deferred)
        assertFalse(during.create)
        assertEquals(first.id, during.id)
        assertEquals("1", kv.get("n.ai_live.ch_n"))

        val again = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), true, true)
        assertEquals(first.id, again.id)

        val after = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), false, true)
        assertTrue(after.create)
        assertFalse(after.deferred)
        assertEquals(listOf(first.id), after.deleteIds)
        assertEquals("bageo_ai_live_${NotifyRules.channelHash("banner", true, false, "system")}_v2", after.id)
        assertEquals(NotifyRules.IMPORTANCE_HIGH, after.spec.importance)

        val settled = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), false, true)
        assertFalse(settled.create)
        assertEquals(after.id, settled.id)
    }

    @Test
    fun other_events_rebuild_at_once_even_while_a_call_is_running() {
        val kv = MemoryNotifyKv()
        val first = NotifyRules.resolve(kv, NotifyEvent.SUMMARY, event(kv, NotifyEvent.SUMMARY), true, false)
        assertEquals("bageo_summary_b10f24_v1", first.id)
        assertTrue(NotifySettingsStore.set(kv, "summary", "style", "banner"))
        val next = NotifyRules.resolve(kv, NotifyEvent.SUMMARY, event(kv, NotifyEvent.SUMMARY), true, true)
        assertTrue(next.create)
        assertEquals(listOf(first.id), next.deleteIds)
        assertTrue(next.id.endsWith("_v2"))
        assertNotEquals(first.id, next.id)
    }

    @Test
    fun a_channel_the_user_deleted_comes_back_under_a_new_id() {
        val kv = MemoryNotifyKv()
        val first = NotifyRules.resolve(kv, NotifyEvent.SCAM, event(kv, NotifyEvent.SCAM), false, false)
        val back = NotifyRules.resolve(kv, NotifyEvent.SCAM, event(kv, NotifyEvent.SCAM), false, false)
        assertTrue(back.create)
        assertNotEquals(first.id, back.id)
        assertEquals("bageo_scam_${NotifyRules.channelHash("tray", false, false, "system")}_v2", back.id)
    }

    @Test
    fun the_app_setting_wins_over_a_changed_system_channel() {
        val spec = NotifyRules.specFor(event(MemoryNotifyKv(), NotifyEvent.SUMMARY))
        assertFalse(NotifyRules.drifted(spec, ChannelActual(3, true, false, -1000)))
        assertTrue(NotifyRules.drifted(spec, ChannelActual(3, false, false, -1000)))
        assertTrue(NotifyRules.drifted(spec, ChannelActual(2, true, false, -1000)))
        assertTrue(NotifyRules.drifted(spec, ChannelActual(3, true, true, -1000)))
        assertTrue(NotifyRules.drifted(spec, ChannelActual(3, true, false, 1)))
        val kv = MemoryNotifyKv()
        val first = NotifyRules.resolve(kv, NotifyEvent.SUMMARY, event(kv, NotifyEvent.SUMMARY), false, false)
        val forced = NotifyRules.resolve(kv, NotifyEvent.SUMMARY, event(kv, NotifyEvent.SUMMARY), false, true, force = true)
        assertTrue(forced.create)
        assertEquals(listOf(first.id), forced.deleteIds)
    }

    @Test
    fun lock_setting_maps_to_visibility() {
        assertEquals(0, NotifyRules.notificationVisibility("system"))
        assertEquals(1, NotifyRules.notificationVisibility("full"))
        assertEquals(-1, NotifyRules.notificationVisibility("hidden"))
        assertEquals(-1000, NotifyRules.channelLockVisibility("system"))
        assertEquals(1, NotifyRules.channelLockVisibility("full"))
        assertEquals(-1, NotifyRules.channelLockVisibility("hidden"))
    }

    @Test
    fun writes_are_checked_and_clamped() {
        val kv = MemoryNotifyKv()
        assertTrue(NotifySettingsStore.set(kv, "scam", "style", "banner"))
        assertEquals("banner", event(kv, NotifyEvent.SCAM).style)
        assertFalse(NotifySettingsStore.set(kv, "scam", "style", "popup"))
        assertFalse(NotifySettingsStore.set(kv, "scam", "style", "全螢幕"))
        assertFalse(NotifySettingsStore.set(kv, "scam", "lock", "مخفي"))
        assertFalse(NotifySettingsStore.set(kv, "nope", "on", "true"))
        assertFalse(NotifySettingsStore.set(kv, "scam", "color", "red"))
        assertTrue(NotifySettingsStore.set(kv, "scam", "sound", "on"))
        assertTrue(event(kv, NotifyEvent.SCAM).sound)
        assertEquals("on", kv.get("n.scam.sound"))
        assertTrue(NotifySettingsStore.set(kv, "scam", "vibrate", "true"))
        assertEquals("on", kv.get("n.scam.vibrate"))
        assertTrue(NotifySettingsStore.set(kv, "scam", "lock", "hidden"))
        assertEquals("hidden", event(kv, NotifyEvent.SCAM).lock)

        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "on", "true"))
        assertTrue(NotifySettingsStore.load(kv).ringPreviewOn)
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "secs", "1"))
        assertEquals(3, NotifySettingsStore.load(kv).ringPreviewSecs)
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "secs", "99"))
        assertEquals(8, NotifySettingsStore.load(kv).ringPreviewSecs)
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "secs", "5"))
        assertEquals(5, NotifySettingsStore.load(kv).ringPreviewSecs)
        assertFalse(NotifySettingsStore.set(kv, "ring_preview", "secs", "six"))
        assertTrue(NotifySettingsStore.set(kv, "live", "translate", "off"))
        assertEquals("off", NotifySettingsStore.load(kv).liveTranslate)
        assertFalse(NotifySettingsStore.set(kv, "live", "translate", "on"))
        assertTrue(NotifySettingsStore.set(kv, "island", "vendor", "off"))
        assertEquals("off", NotifySettingsStore.load(kv).vendorIsland)
    }

    @Test
    fun broken_stored_values_fall_back_to_the_defaults() {
        val kv = MemoryNotifyKv()
        kv.put("n.summary.style", "???")
        kv.put("n.summary.on", "maybe")
        kv.put("n.ring_preview.secs", "-4")
        kv.put("n.live.translate", "")
        val s = NotifySettingsStore.load(kv)
        assertEquals("tray", s.events.getValue(NotifyEvent.SUMMARY).style)
        assertTrue(s.events.getValue(NotifyEvent.SUMMARY).on)
        assertEquals(3, s.ringPreviewSecs)
        assertEquals("auto", s.liveTranslate)
    }

    @Test
    fun float_position_is_a_ratio() {
        val kv = MemoryNotifyKv()
        assertNull(NotifySettingsStore.floatPosition(kv))
        assertTrue(NotifySettingsStore.set(kv, "float", "x", "0.25"))
        assertTrue(NotifySettingsStore.set(kv, "float", "y", "7"))
        assertEquals(0.25 to 1.0, NotifySettingsStore.floatPosition(kv))
        assertFalse(NotifySettingsStore.set(kv, "float", "x", "NaN"))
    }

    @Test
    fun local_notice_kinds_pick_their_event() {
        assertEquals(NotifyEvent.SUMMARY, NotifyRules.eventForKind("summary"))
        assertEquals(NotifyEvent.SUMMARY, NotifyRules.eventForKind("call_summary"))
        assertEquals(NotifyEvent.SCAM, NotifyRules.eventForKind("scam"))
        assertEquals(NotifyEvent.SCAM, NotifyRules.eventForKind("scam_summary"))
        assertEquals(NotifyEvent.ERRAND_RESULT, NotifyRules.eventForKind("errand_result"))
        assertEquals(NotifyEvent.AI_QUESTION, NotifyRules.eventForKind("ai_question"))
        assertEquals(NotifyEvent.REMINDER, NotifyRules.eventForKind(" Reminder "))
        assertEquals(NotifyEvent.SUMMARY, NotifyRules.eventForKind(null))
        assertEquals(NotifyEvent.SUMMARY, NotifyRules.eventForKind("from_the_future"))
        assertEquals(NotifyEvent.SCAM, NotifyRules.eventForKind("from_the_future", scamFlag = true))
        assertEquals(NotifyEvent.SUMMARY, NotifyRules.eventForKind("summary", scamFlag = true))
        assertEquals(5, setOf(1000, 1200, 1400, 1600, 1800).size)
        val bases = listOf(NotifyEvent.SUMMARY, NotifyEvent.SCAM, NotifyEvent.ERRAND_RESULT, NotifyEvent.AI_QUESTION, NotifyEvent.REMINDER)
            .map { LocalNotices.baseId(it) }
        assertEquals(listOf(1000, 1200, 1400, 1600, 1800), bases)
    }

    @Test
    fun channel_names_from_the_agent_keep_every_script_and_replace_the_old_set() {
        val kv = MemoryNotifyKv()
        val names = mapOf(
            "evt_ai_live" to "AI กำลังรับสาย",
            "evt_urgent" to "مكالمة عاجلة",
            "evt_scam" to "e\u0301tranger \uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67 \u202Bאזהרה\u202C",
            "evt_summary" to "通話の要約",
            "evt_reminder" to "रिमाइंडर",
            "btn_reject" to "拒接",
            "evt_empty" to "  ",
        )
        NotifySettingsStore.putLabels(kv, names)
        for ((k, v) in names) {
            if (k == "evt_empty" || k == "btn_reject") assertNull(NotifySettingsStore.label(kv, k)) else assertEquals(v, NotifySettingsStore.label(kv, k))
        }
        NotifySettingsStore.putLabels(kv, mapOf("evt_summary" to "Call summary"))
        assertNull(NotifySettingsStore.label(kv, "evt_ai_live"))
        assertEquals("Call summary", NotifySettingsStore.label(kv, "evt_summary"))
    }

    @Test
    fun an_old_channel_with_a_live_notification_is_kept_for_later() {
        val kv = MemoryNotifyKv()
        val (now, later) = NotifyRules.legacyPurgePlan(kv, setOf("bageo_live_call", "call_stream_silent"))
        assertEquals(listOf("bageo_owner_calls", "bageo_call_summaries"), now)
        assertEquals(listOf("bageo_live_call"), later)
        NotifyRules.setLegacyLeft(kv, later)
        val (nowAfter, laterAfter) = NotifyRules.legacyPurgePlan(kv, emptySet())
        assertEquals(listOf("bageo_live_call"), nowAfter)
        assertTrue(laterAfter.isEmpty())
    }

    @Test
    fun nothing_is_deleted_when_the_active_list_cannot_be_read() {
        val kv = MemoryNotifyKv()
        val (now, later) = NotifyRules.legacyPurgePlan(kv, null)
        assertTrue(now.isEmpty())
        assertEquals(NotifyRules.LEGACY_CHANNEL_IDS, later)
        assertFalse(NotifyRules.canDelete("bageo_summary_b10f24_v1", null))
        assertTrue(NotifyRules.canDelete("bageo_summary_b10f24_v1", emptySet()))
        assertFalse(NotifyRules.canDelete("bageo_summary_b10f24_v1", setOf("bageo_summary_b10f24_v1")))
    }

    @Test
    fun ai_live_counts_as_in_use_when_the_active_list_cannot_be_read() {
        val kv = MemoryNotifyKv()
        val first = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), false, false)
        assertTrue(NotifyRules.aiLiveInUse(first.id, null))
        assertTrue(NotifyRules.aiLiveInUse(first.id, setOf(first.id)))
        assertFalse(NotifyRules.aiLiveInUse(first.id, setOf("other")))
        assertFalse(NotifyRules.aiLiveInUse(null, null))

        assertTrue(NotifySettingsStore.set(kv, "ai_live", "style", "banner"))
        val inUse = NotifyRules.aiLiveInUse(first.id, null)
        val held = NotifyRules.resolve(kv, NotifyEvent.AI_LIVE, event(kv, NotifyEvent.AI_LIVE), inUse, true)
        assertTrue(held.deferred)
        assertEquals(first.id, held.id)
        assertTrue(held.deleteIds.isEmpty())
        assertEquals("1", kv.get("n.ai_live.ch_n"))
    }

    @Test
    fun old_channels_are_deleted_one_by_one_and_leftovers_are_remembered() {
        val kv = MemoryNotifyKv()
        assertEquals(listOf("bageo_live_call", "bageo_owner_calls", "bageo_call_summaries"), NotifyRules.legacyLeft(kv))
        NotifyRules.setLegacyLeft(kv, listOf("bageo_live_call"))
        assertEquals(listOf("bageo_live_call"), NotifyRules.legacyLeft(kv))
        NotifyRules.setLegacyLeft(kv, emptyList())
        assertTrue(NotifyRules.legacyLeft(kv).isEmpty())
    }
}
