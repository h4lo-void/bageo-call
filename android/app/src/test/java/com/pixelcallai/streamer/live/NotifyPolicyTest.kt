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
        check(NotifyEvent.REMINDER, "banner", true, false, "system")
        assertEquals(8, s.events.size)
        assertEquals("auto", s.liveTranslate)
        assertFalse(s.ringPreviewOn)
        assertNull(NotifySettingsStore.oldRingPreviewSecs(MemoryNotifyKv()))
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
        assertFalse(NotifyRules.keepFullScreen("full", true, channelPopLow = true))
        for (style in listOf("float", "banner", "tray")) assertFalse(style, NotifyRules.keepFullScreen(style, true))
    }

    @Test
    fun system_call_busy_catches_normal_phone_ringing_in_call_and_voip_modes() {
        assertFalse(NotifyRules.isSystemCallBusy(audioMode = 0, telephonyCallState = 0, telecomInCall = false))
        assertTrue(NotifyRules.isSystemCallBusy(audioMode = 0, telephonyCallState = 1, telecomInCall = false))
        assertTrue(NotifyRules.isSystemCallBusy(audioMode = 0, telephonyCallState = 2, telecomInCall = false))
        assertTrue(NotifyRules.isSystemCallBusy(audioMode = 0, telephonyCallState = 0, telecomInCall = true))
        for (mode in listOf(
            NotifyRules.AUDIO_MODE_RINGTONE,
            NotifyRules.AUDIO_MODE_IN_CALL,
            NotifyRules.AUDIO_MODE_IN_COMMUNICATION,
            NotifyRules.AUDIO_MODE_CALL_SCREENING,
        )) {
            assertTrue("mode=$mode", NotifyRules.isSystemCallBusy(audioMode = mode, telephonyCallState = 0, telecomInCall = false))
        }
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
        assertFalse("one ring time, Bageo's own", NotifySettingsStore.set(kv, "ring_preview", "secs", "5"))
        kv.put("n.ring_preview.secs", "99")
        assertEquals(8, NotifySettingsStore.oldRingPreviewSecs(kv))
        NotifySettingsStore.dropOldRingPreviewSecs(kv)
        assertNull(NotifySettingsStore.oldRingPreviewSecs(kv))
        assertTrue(NotifySettingsStore.set(kv, "live", "translate", "off"))
        assertEquals("off", NotifySettingsStore.load(kv).liveTranslate)
        assertFalse(NotifySettingsStore.set(kv, "live", "translate", "on"))
        assertFalse(NotifySettingsStore.set(kv, "island", "vendor", "off"))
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
        assertEquals(3, NotifySettingsStore.oldRingPreviewSecs(kv))
        assertEquals("auto", s.liveTranslate)
    }

    /** What [LiveCallHub] reads before the app has opened and adopted. */
    private fun ringsMs(kv: NotifyKv, previewOn: Boolean, agentMs: Long, standalone: Boolean): Long {
        val old = NotifySettingsStore.legacyRingSecs(kv, previewOn, standalone)
        return if (!previewOn) agentMs else LiveFrames.previewRingMs(agentMs, old)
    }

    @Test
    fun an_upgrade_with_the_preview_on_and_no_stored_seconds_still_rings_six_before_the_app_opens() {
        val kv = MemoryNotifyKv()
        kv.put("n.ring_preview.on", "true")
        assertFalse(NotifySettingsStore.ringSecsAdopted(kv))
        assertNull(NotifySettingsStore.oldRingPreviewSecs(kv))
        assertEquals(6_000L, ringsMs(kv, previewOn = true, agentMs = 3_000L, standalone = true))
    }

    @Test
    fun a_fresh_install_that_later_turns_the_preview_on_keeps_bageos_ring_time() {
        val kv = MemoryNotifyKv()
        val off = NotifySettingsStore.planRingAdopt(storedSecs = null, previewOn = false, already = false, patchOk = true)
        assertNull(off.writeMs)
        assertTrue(off.mark)
        NotifySettingsStore.markRingSecsAdopted(kv)
        kv.put("n.ring_preview.on", "true")
        assertNull(NotifySettingsStore.legacyRingSecs(kv, previewOn = true, standalone = true))
        assertEquals(3_000L, ringsMs(kv, previewOn = true, agentMs = 3_000L, standalone = true))
    }

    @Test
    fun stored_old_seconds_are_adopted_as_before() {
        val on = NotifySettingsStore.planRingAdopt(storedSecs = 8, previewOn = true, already = false, patchOk = true)
        assertEquals(8_000 to true, on.writeMs to on.mark)
        val off = NotifySettingsStore.planRingAdopt(storedSecs = 8, previewOn = false, already = false, patchOk = false)
        assertEquals(null to true, off.writeMs to off.mark)
        val kv = MemoryNotifyKv()
        kv.put("n.ring_preview.secs", "8")
        assertEquals(8, NotifySettingsStore.legacyRingSecs(kv, previewOn = true, standalone = true))
    }

    @Test
    fun a_failed_settings_write_does_not_mark_the_adoption_done() {
        val failed = NotifySettingsStore.planRingAdopt(storedSecs = null, previewOn = true, already = false, patchOk = false)
        assertEquals(6_000 to false, failed.writeMs to failed.mark)
        val stored = NotifySettingsStore.planRingAdopt(storedSecs = 5, previewOn = true, already = false, patchOk = false)
        assertEquals(5_000 to false, stored.writeMs to stored.mark)
        val kv = MemoryNotifyKv()
        kv.put("n.ring_preview.on", "true")
        assertEquals(6_000L, ringsMs(kv, previewOn = true, agentMs = 3_000L, standalone = true))
    }

    @Test
    fun changing_the_seconds_after_adoption_is_not_put_back_to_six() {
        val kv = MemoryNotifyKv()
        NotifySettingsStore.markRingSecsAdopted(kv)
        kv.put("n.ring_preview.on", "true")
        val again = NotifySettingsStore.planRingAdopt(storedSecs = null, previewOn = true, already = true, patchOk = true)
        assertEquals(null to true, again.writeMs to again.mark)
        assertNull(NotifySettingsStore.legacyRingSecs(kv, previewOn = true, standalone = true))
        assertEquals(3_000L, ringsMs(kv, previewOn = true, agentMs = 3_000L, standalone = true))
    }

    @Test
    fun the_computer_linked_app_does_not_invent_six_seconds_from_a_missing_mark() {
        val kv = MemoryNotifyKv()
        kv.put("n.ring_preview.on", "true")
        assertNull(NotifySettingsStore.legacyRingSecs(kv, previewOn = true, standalone = false))
        assertEquals(3_000L, ringsMs(kv, previewOn = true, agentMs = 3_000L, standalone = false))
        kv.put("n.ring_preview.secs", "7")
        assertEquals(7, NotifySettingsStore.legacyRingSecs(kv, previewOn = true, standalone = false))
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

    private fun s(style: String, sound: Boolean = true, vibrate: Boolean = true, lock: String = "system", on: Boolean = true) =
        EventSetting(on, style, sound, vibrate, lock)

    @Test
    fun an_urgent_prompt_switched_off_goes_back_to_the_ai_and_nothing_alerts() {
        val p = NotifyRules.ownerAlert(urgent = true, s = s("full", on = false), screenLocked = false)
        assertTrue(p.declineUrgent)
        assertFalse(p.notice)
        assertFalse(p.ring)
        assertFalse(p.vibrate)
        assertFalse(p.launchScreen)
        assertFalse(p.floatCard)
        assertFalse(p.fullScreen)
    }

    @Test
    fun an_important_call_switched_off_keeps_one_quiet_notice_and_never_rings() {
        for (locked in listOf(true, false)) {
            val p = NotifyRules.ownerAlert(urgent = false, s = s("full", on = false), screenLocked = locked)
            assertFalse(p.declineUrgent)
            assertTrue(p.notice)
            assertTrue(p.quietNotice)
            assertFalse(p.ring)
            assertFalse(p.vibrate)
            assertFalse(p.launchScreen)
            assertFalse(p.fullScreen)
            assertFalse(p.floatCard)
        }
    }

    @Test
    fun the_owners_ring_follows_sound_and_vibrate_for_both_events() {
        for (urgent in listOf(true, false)) {
            for (style in listOf("full", "float", "banner", "tray")) {
                for (sound in listOf(true, false)) {
                    for (vibrate in listOf(true, false)) {
                        val p = NotifyRules.ownerAlert(urgent, s(style, sound, vibrate), screenLocked = false)
                        val what = "$urgent $style $sound $vibrate"
                        assertEquals(what, sound, p.ring)
                        assertEquals(what, vibrate, p.vibrate)
                        assertFalse(what, p.declineUrgent)
                        assertTrue(what, p.notice)
                        assertFalse(what, p.quietNotice)
                    }
                }
            }
        }
    }

    @Test
    fun only_style_full_opens_the_call_screen_and_only_float_draws_the_card() {
        for (urgent in listOf(true, false)) {
            val full = NotifyRules.ownerAlert(urgent, s("full"), screenLocked = false)
            assertTrue(full.launchScreen)
            assertTrue(full.fullScreen)
            assertFalse(full.floatCard)
            val float = NotifyRules.ownerAlert(urgent, s("float"), screenLocked = false)
            assertFalse(float.launchScreen)
            assertFalse(float.fullScreen)
            assertTrue(float.floatCard)
            for (style in listOf("banner", "tray")) {
                val p = NotifyRules.ownerAlert(urgent, s(style), screenLocked = true)
                assertFalse(style, p.launchScreen)
                assertFalse(style, p.fullScreen)
                assertFalse(style, p.floatCard)
                assertFalse(style, p.quietNotice)
            }
        }
    }

    @Test
    fun a_hidden_lock_screen_never_gets_the_full_screen_call() {
        val locked = NotifyRules.ownerAlert(urgent = false, s = s("full", lock = "hidden"), screenLocked = true)
        assertFalse(locked.launchScreen)
        assertFalse(locked.fullScreen)
        assertTrue(locked.ring)
        assertTrue(locked.notice)
        val open = NotifyRules.ownerAlert(urgent = false, s = s("full", lock = "hidden"), screenLocked = false)
        assertTrue(open.launchScreen)
        val shown = NotifyRules.ownerAlert(urgent = true, s = s("full", lock = "full"), screenLocked = true)
        assertTrue(shown.launchScreen)
    }

    @Test
    fun a_tray_owner_channel_does_not_pop_up() {
        assertEquals(NotifyRules.IMPORTANCE_DEFAULT, NotifyRules.specFor(s("tray", sound = true)).importance)
        assertEquals(NotifyRules.IMPORTANCE_LOW, NotifyRules.specFor(s("tray", sound = false, vibrate = false)).importance)
        assertEquals(NotifyRules.IMPORTANCE_HIGH, NotifyRules.specFor(s("banner", sound = false, vibrate = false)).importance)
    }

    @Test
    fun the_standby_notice_differs_with_the_keep_notice_switch() {
        val kept = NotifyRules.idleNotice(persistent = true, aiMode = true)
        assertEquals("bageo_service_idle", kept.channelId)
        assertTrue(kept.lowChannel)
        assertFalse(kept.minPriority)
        assertFalse(kept.deferred)
        assertTrue(kept.switchButton)
        assertFalse(NotifyRules.idleNotice(persistent = true, aiMode = false).switchButton)
        val folded = NotifyRules.idleNotice(persistent = false, aiMode = true)
        assertEquals("call_stream_silent", folded.channelId)
        assertFalse(folded.lowChannel)
        assertTrue(folded.minPriority)
        assertTrue(folded.deferred)
        assertFalse(folded.switchButton)
        assertNotEquals(kept, folded)
    }

    @Test
    fun a_scam_verdict_in_a_call_alerts_once_per_call() {
        fun alert(
            kind: String = "scam",
            released: Boolean = false,
            active: Boolean = true,
            owner: Boolean = false,
            id: String = "rec_demo_1",
            before: String? = null,
            on: Boolean = true,
        ) = NotifyRules.scamAlertInCall(kind, released, active, owner, id, before, on)
        assertTrue(alert())
        assertTrue(alert(kind = " Scam "))
        assertFalse(alert(before = "rec_demo_1"))
        assertTrue(alert(before = "rec_demo_0"))
        assertFalse(alert(kind = "sales"))
        assertFalse(alert(released = true))
        assertFalse(alert(active = false))
        assertFalse(alert(owner = true))
        assertFalse(alert(id = " "))
        assertFalse(alert(on = false))
    }

    @Test
    fun the_in_call_scam_notice_and_the_scam_summary_share_one_slot() {
        // Same tag: the summary after the call replaces the in-call notice quietly instead of ringing again.
        val inCall = LocalNotices.summaryTag(NotifyRules.eventForKind("scam", true), "rec_demo_1")
        val summary = LocalNotices.summaryTag(NotifyRules.eventForKind("scam_summary", true), "rec_demo_1")
        assertEquals(inCall, summary)
        assertNotEquals(inCall, LocalNotices.summaryTag(NotifyEvent.SUMMARY, "rec_demo_1"))
    }

    @Test
    fun a_write_rebuilds_a_channel_the_system_changed_or_blocked() {
        val setting = s("banner", sound = true, vibrate = false)
        val spec = NotifyRules.specFor(setting)
        val same = ChannelActual(spec.importance, spec.sound, spec.vibrate, spec.channelLockVisibility)
        assertFalse(NotifyRules.healOnSet(spec, same, on = true))
        assertTrue(NotifyRules.healOnSet(spec, same.copy(importance = 0), on = true))
        assertTrue(NotifyRules.healOnSet(spec, same.copy(importance = NotifyRules.IMPORTANCE_DEFAULT), on = true))
        assertTrue(NotifyRules.healOnSet(spec, same.copy(hasSound = false), on = false))

        // The rebuild is a new versioned channel; the old one is queued for deletion.
        val kv = MemoryNotifyKv()
        assertTrue(NotifySettingsStore.set(kv, "errand_result", "vibrate", "off"))
        val first = NotifyRules.resolve(kv, NotifyEvent.ERRAND_RESULT, event(kv, NotifyEvent.ERRAND_RESULT), false, false)
        assertTrue(first.id.endsWith("_v1"))
        val kept = NotifyRules.resolve(kv, NotifyEvent.ERRAND_RESULT, event(kv, NotifyEvent.ERRAND_RESULT), false, true)
        assertFalse(kept.create)
        val healed = NotifyRules.resolve(kv, NotifyEvent.ERRAND_RESULT, event(kv, NotifyEvent.ERRAND_RESULT), false, true, force = true)
        assertTrue(healed.create)
        assertTrue(healed.id.endsWith("_v2"))
        assertEquals(listOf(first.id), healed.deleteIds)
        assertEquals(NotifyRules.IMPORTANCE_HIGH, healed.spec.importance)
    }

    @Test
    fun the_system_channel_is_read_back_for_the_settings_page() {
        val banner = s("banner", sound = true)
        val ok = NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_HIGH, true, false, banner)
        assertEquals(ChannelDiag("ch_demo", blocked = false, popBlocked = false, soundOff = false, popLow = false), ok)
        assertTrue(NotifyRules.channelDiag("ch_demo", 0, true, false, banner).blocked)
        assertTrue(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_HIGH, true, true, banner).blocked)
        val lowered = NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_DEFAULT, true, false, banner)
        assertTrue(lowered.popBlocked)
        assertFalse(lowered.blocked)
        // Tray never pops up anyway; float draws its own card.
        assertFalse(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_LOW, true, false, s("tray")).popBlocked)
        assertFalse(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_LOW, true, false, s("float")).popBlocked)
        assertTrue(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_LOW, true, false, s("float")).popLow)
        assertTrue(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_HIGH, false, false, banner).soundOff)
        assertFalse(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_HIGH, false, false, s("float")).soundOff)
        assertFalse(NotifyRules.channelDiag("ch_demo", NotifyRules.IMPORTANCE_HIGH, false, false, s("banner", sound = false)).soundOff)
        // Not readable: nothing is claimed.
        assertEquals(ChannelDiag("x", false, false, false, false), NotifyRules.channelDiag("x", null, false, false, banner))
    }

    @Test
    fun effective_style_says_what_really_happens() {
        fun eff(
            key: String = "summary",
            setting: EventSetting = s("banner"),
            enabled: Boolean = true,
            blocked: Boolean = false,
            pop: Boolean = false,
            sdk: Int = 35,
            promote: Boolean = false,
            overlay: Boolean = true,
            fsi: Boolean = true,
            popLow: Boolean = pop,
        ) = NotifyRules.effectiveStyle(key, setting, enabled, blocked, pop, sdk, promote, overlay, fsi, popLow)
        assertEquals("banner", eff())
        assertEquals("off", eff(setting = s("banner", on = false)))
        assertEquals("off", eff(enabled = false))
        assertEquals("off", eff(blocked = true))
        assertEquals("live_chip", eff(key = "ai_live", setting = s("float"), sdk = 36, promote = true))
        assertEquals("float", eff(key = "ai_live", setting = s("float"), sdk = 35, promote = true))
        assertEquals("float", eff(key = "ai_live", setting = s("float"), sdk = 36, promote = false))
        assertEquals("float", eff(key = "summary", setting = s("float"), sdk = 36, promote = true))
        assertEquals("banner", eff(setting = s("float"), overlay = false))
        assertEquals("tray", eff(setting = s("float"), overlay = false, popLow = true))
        assertEquals("banner", eff(setting = s("full"), fsi = false))
        assertEquals("tray", eff(setting = s("full"), fsi = false, pop = true))
        assertEquals("tray", eff(setting = s("full"), pop = true))
        assertEquals("tray", eff(setting = s("banner"), pop = true))
        assertEquals("full", eff(setting = s("full")))
        assertEquals("tray", eff(setting = s("tray")))
        assertEquals("float", eff(setting = s("float")))
    }

    @Test
    fun ringer_mode_names() {
        assertEquals("silent", NotifyRules.ringerModeName(0))
        assertEquals("vibrate", NotifyRules.ringerModeName(1))
        assertEquals("normal", NotifyRules.ringerModeName(2))
    }

    @Test
    fun a_tapped_notice_opens_its_tab_or_its_call() {
        assertEquals(LocalNotices.OpenTarget("errands", ""), LocalNotices.openTarget(NotifyEvent.ERRAND_RESULT, "", "rec_demo_1"))
        assertEquals(LocalNotices.OpenTarget("errands", ""), LocalNotices.openTarget(NotifyEvent.AI_QUESTION, "", ""))
        assertEquals(LocalNotices.OpenTarget("calls", ""), LocalNotices.openTarget(NotifyEvent.REMINDER, "", ""))
        assertEquals(LocalNotices.OpenTarget("", "rec_demo_1"), LocalNotices.openTarget(NotifyEvent.REMINDER, "", "rec_demo_1"))
        assertEquals(LocalNotices.OpenTarget("", "rec_demo_1"), LocalNotices.openTarget(NotifyEvent.SUMMARY, " ", "rec_demo_1"))
        assertEquals(LocalNotices.OpenTarget("calls", ""), LocalNotices.openTarget(NotifyEvent.SUMMARY, "", ""))
        assertEquals(LocalNotices.OpenTarget("settings", ""), LocalNotices.openTarget(NotifyEvent.SUMMARY, " settings ", "rec_demo_1"))
        // A booking notice names the bookings tab, which wins over its call.
        assertEquals(LocalNotices.OpenTarget("bookings", ""), LocalNotices.openTarget(NotifyEvent.REMINDER, "bookings", "rec_demo_1"))
        // The booking it is about; nothing that could not be one, and on no other tab.
        assertEquals(LocalNotices.OpenTarget("bookings", "", "task-1"), LocalNotices.openTarget(NotifyEvent.REMINDER, "bookings", "rec_demo_1", " task-1 "))
        assertEquals(LocalNotices.OpenTarget("bookings", ""), LocalNotices.openTarget(NotifyEvent.REMINDER, "bookings", "rec_demo_1", "a')+b"))
        assertEquals(LocalNotices.OpenTarget("errands", ""), LocalNotices.openTarget(NotifyEvent.ERRAND_RESULT, "", "rec_demo_1", "task-1"))
        assertEquals(
            "if(window.__openMobileTab)window.__openMobileTab('bookings','task-1');else location.hash='bookings/task-1';",
            LocalNotices.openScript("bookings", "task-1"),
        )
        assertEquals(
            "if(window.__openMobileTab)window.__openMobileTab('errands','');else location.hash='errands';",
            LocalNotices.openScript("errands", "a')+b"),
        )
        assertNull(LocalNotices.openScript("x')", ""))
    }

    @Test
    fun a_preview_card_has_its_own_timeout_and_real_cards_keep_theirs() {
        val pi: android.app.PendingIntent? = null
        val preview = FloatEventCard(NotifyEvent.URGENT, "t", "x", emptyList(), pi, allowOverBageo = true, autoDismissMs = 8_000L)
        assertEquals(8_000L, FloatEvents.dismissAfterMs(preview))
        assertNull(FloatEvents.dismissAfterMs(preview.copy(autoDismissMs = null)))
        assertEquals(9_000L, FloatEvents.dismissAfterMs(FloatEventCard(NotifyEvent.SUMMARY, "t", "x", emptyList(), pi)))
        assertFalse(FloatEventCard(NotifyEvent.SUMMARY, "t", "x", emptyList(), pi).allowOverBageo)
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

    @Test
    fun the_question_channel_is_not_made_at_start_and_every_other_one_is() {
        assertEquals(NotifyEvent.entries - NotifyEvent.AI_QUESTION, NotifyRules.readyAtStart())
        assertEquals(listOf(NotifyEvent.AI_QUESTION), NotifyEvent.entries.filter { NotifyRules.madeOnDemand(it) })
    }

    @Test
    fun a_question_channel_from_an_older_version_goes_once_and_no_other_channel_changes() {
        val kv = MemoryNotifyKv()
        for (e in NotifyEvent.entries) NotifyRules.resolve(kv, e, event(kv, e), false, false)
        NotifyRules.setLegacyLeft(kv, listOf("bageo_owner_calls"))
        kv.put("n.ai_question.drift_ok", "x")
        assertTrue(NotifySettingsStore.set(kv, "ai_question", "style", "tray"))
        val old = kv.get("n.ai_question.ch_id")!!
        val others = kv.map.filterKeys { !it.startsWith("n.ai_question.") }
        val deleted = mutableListOf<String>()
        fun retire(active: Set<String>?, works: Boolean = true) = NotifyRules.retireOnDemand(kv, active) {
            deleted += it
            works
        }
        // A notice is still up, or the system does not say: nothing is deleted.
        retire(setOf(old))
        retire(null)
        assertTrue(deleted.isEmpty())
        assertEquals(old, kv.get("n.ai_question.ch_id"))
        // The system refused: tried again later.
        retire(emptySet(), works = false)
        assertEquals(old, kv.get("n.ai_question.ch_id"))
        retire(setOf("bageo_owner_calls"))
        assertEquals(listOf(old, old), deleted)
        assertNull(kv.get("n.ai_question.ch_id"))
        assertNull(kv.get("n.ai_question.drift_ok"))
        assertEquals(others, kv.map.filterKeys { !it.startsWith("n.ai_question.") })
        assertEquals("tray", event(kv, NotifyEvent.AI_QUESTION).style)

        // A real question still gets its channel, under a new id, and keeps it from then on.
        val made = NotifyRules.resolve(kv, NotifyEvent.AI_QUESTION, event(kv, NotifyEvent.AI_QUESTION), false, false)
        assertTrue(made.create)
        assertNotEquals(old, made.id)
        assertTrue(made.deleteIds.isEmpty())
        retire(emptySet())
        assertEquals(2, deleted.size)
        assertEquals(made.id, kv.get("n.ai_question.ch_id"))
    }

    @Test
    fun a_new_install_has_no_question_channel_to_delete() {
        val kv = MemoryNotifyKv()
        NotifyRules.retireOnDemand(kv, emptySet()) { throw AssertionError("nothing to delete: $it") }
        assertNull(kv.get("n.ai_question.ch_id"))
        assertTrue(NotifyRules.resolve(kv, NotifyEvent.AI_QUESTION, event(kv, NotifyEvent.AI_QUESTION), false, false).create)
    }
    @Test
    fun owner_ring_channels_stay_silent_so_only_owner_ring_plays_sound_and_vibration() {
        for (e in listOf(NotifyEvent.IMPORTANT_CALL, NotifyEvent.URGENT)) {
            assertTrue(NotifyRules.usesAppRing(e))
            val high = NotifyRules.specFor(s("full", sound = true, vibrate = true), e)
            assertEquals(NotifyRules.IMPORTANCE_HIGH, high.importance)
            assertFalse(high.sound)
            assertFalse(high.vibrate)
            val tray = NotifyRules.specFor(s("tray", sound = true, vibrate = true), e)
            assertEquals(NotifyRules.IMPORTANCE_LOW, tray.importance)
            assertFalse(tray.sound)
            assertFalse(tray.vibrate)
            val diag = NotifyRules.channelDiag("ch_owner", NotifyRules.IMPORTANCE_HIGH, hasSound = false, groupBlocked = false, s("full", sound = true), e)
            assertFalse(diag.soundOff)
        }
        for (e in listOf(NotifyEvent.AI_LIVE, NotifyEvent.SCAM, NotifyEvent.SUMMARY, NotifyEvent.ERRAND_RESULT, NotifyEvent.AI_QUESTION, NotifyEvent.REMINDER)) {
            assertFalse(NotifyRules.usesAppRing(e))
        }
    }

    @Test
    fun blocked_or_lowered_owner_channels_match_system_diagnostics_and_preview() {
        val blockedUrgent = NotifyRules.ownerAlert(urgent = true, s = s("full"), screenLocked = false, channelBlocked = true)
        assertTrue(blockedUrgent.declineUrgent)
        assertFalse(blockedUrgent.notice)
        assertFalse(blockedUrgent.ring)
        assertFalse(blockedUrgent.vibrate)
        assertFalse(blockedUrgent.launchScreen)

        val blockedImportant = NotifyRules.ownerAlert(urgent = false, s = s("full"), screenLocked = false, channelBlocked = true)
        assertFalse(blockedImportant.declineUrgent)
        assertTrue(blockedImportant.notice)
        assertTrue(blockedImportant.quietNotice)
        assertFalse(blockedImportant.ring)
        assertFalse(blockedImportant.vibrate)
        assertFalse(blockedImportant.launchScreen)

        val appOffImportant = NotifyRules.ownerAlert(urgent = false, s = s("full"), screenLocked = false, notifEnabled = false)
        assertFalse(appOffImportant.notice)
        assertFalse(appOffImportant.ring)
        assertFalse(appOffImportant.vibrate)

        val popLowered = NotifyRules.ownerAlert(urgent = true, s = s("full"), screenLocked = false, channelPopLow = true)
        assertTrue(popLowered.quietNotice)
        assertFalse(popLowered.launchScreen)
        assertFalse(popLowered.fullScreen)
        assertTrue(popLowered.ring)

        val noFsi = NotifyRules.ownerAlert(urgent = false, s = s("full"), screenLocked = false, canFullScreen = false)
        assertFalse(noFsi.launchScreen)
        assertFalse(noFsi.fullScreen)
        assertFalse(noFsi.quietNotice)
        assertTrue(noFsi.ring)
    }

    @Test
    fun alerted_tags_keep_post_call_scam_summary_quiet_even_after_mid_call_notice_is_swiped() {
        val seen = NotifyRules.AlertedTags(limit = 3)
        val inCall = LocalNotices.summaryTag(NotifyRules.eventForKind("scam", true), "rec_demo_1")
        val summary = LocalNotices.summaryTag(NotifyRules.eventForKind("scam_summary", true), "rec_demo_1")
        assertFalse(seen.markAndWasSeen(inCall))
        assertTrue(seen.markAndWasSeen(summary))
        assertFalse(seen.markAndWasSeen(LocalNotices.summaryTag(NotifyEvent.SUMMARY, "rec_demo_1")))
        assertFalse(seen.markAndWasSeen(LocalNotices.summaryTag(NotifyEvent.SCAM, "rec_demo_2")))
        assertFalse(seen.markAndWasSeen(LocalNotices.summaryTag(NotifyEvent.SCAM, "rec_demo_3")))
        // Oldest ("rec_demo_1" scam tag) evicted once limit=3 is exceeded.
        assertFalse(seen.markAndWasSeen(summary))
        assertFalse(seen.markAndWasSeen(null))
        assertFalse(seen.markAndWasSeen(" "))
    }

    @Test
    fun a_question_notice_is_reported_only_when_it_was_posted() {
        assertTrue(LocalNotices.shouldReport(deliverable = true, hasBody = true, replay = false))
        assertTrue(LocalNotices.reportsShown(posted = true, replay = false))
        // Permission or channel off: nothing was posted, so nothing is reported.
        assertFalse(LocalNotices.shouldReport(deliverable = false, hasBody = true, replay = false))
        assertFalse(LocalNotices.reportsShown(posted = false, replay = false))
        // A blank body is not a post either.
        assertFalse(LocalNotices.shouldReport(deliverable = true, hasBody = false, replay = false))
        // A replay of an old notice is not a new delivery.
        assertFalse(LocalNotices.shouldReport(deliverable = true, hasBody = true, replay = true))
        assertFalse(LocalNotices.reportsShown(posted = true, replay = true))
        assertEquals(
            mapOf("type" to "local_notice_shown", "notice_id" to "errand9/q1"),
            LocalNotices.shownFields(" errand9/q1 "),
        )
        assertNull(LocalNotices.shownFields(""))
        assertNull(LocalNotices.shownFields("errand9"))
        assertNull(LocalNotices.shownFields("a')/q1"))
    }

    @Test
    fun a_new_question_replaces_the_old_notice_and_a_tap_names_both_ids() {
        val slot = LocalNotices.questionSlot("errand9")
        assertEquals(slot, LocalNotices.questionSlot("errand9"))
        assertNotEquals(slot, LocalNotices.questionSlot("errand8"))
        assertNull(LocalNotices.questionSlot(" "))
        assertNull(LocalNotices.questionSlot("a')+b"))
        val target = LocalNotices.openTarget(NotifyEvent.AI_QUESTION, "", "", " errand9 ", " q2 ")
        assertEquals(LocalNotices.OpenTarget("errands", "", "errand9", "q2"), target)
        assertEquals(
            mapOf("open_tab" to "errands", "open_item" to "errand9", "open_question" to "q2"),
            LocalNotices.openExtras(target),
        )
        assertEquals(
            "if(window.__openMobileTab)window.__openMobileTab('errands','errand9','q2');else location.hash='errands/errand9/q2';",
            LocalNotices.openScript("errands", "errand9", "q2"),
        )
        // A result notice still opens the tab without a question, and a bad id is dropped.
        assertEquals(LocalNotices.OpenTarget("errands", ""), LocalNotices.openTarget(NotifyEvent.ERRAND_RESULT, "", "rec_demo_1", "errand9", "q1"))
        assertEquals(LocalNotices.OpenTarget("errands", ""), LocalNotices.openTarget(NotifyEvent.AI_QUESTION, "", "", "a')+b", "q1"))
    }

    @Test
    fun the_next_question_of_an_errand_alerts_again_and_only_a_resend_is_quiet() {
        val seen = NotifyRules.AlertedTags()
        val tag = LocalNotices.questionTag("errand9")
        fun repeat(question: String, posted: String?, alerted: NotifyRules.AlertedTags? = seen) =
            LocalNotices.isRepeat(NotifyEvent.AI_QUESTION, tag, question, posted, alerted)

        assertFalse(repeat("q1", null))
        assertTrue(repeat("q1", "q1"))
        assertFalse(repeat("q2", "q1"))
        assertTrue(repeat("q2", "q2"))
        // Dealt with and gone from the shade: sent again, it stays quiet.
        assertTrue(repeat("q1", null))
        assertTrue(repeat("q2", null))
        // Still up from before the app was restarted.
        assertTrue(repeat("q3", "q3", NotifyRules.AlertedTags()))
        // No question id: rather alert.
        assertFalse(repeat("", ""))
        assertFalse(repeat(" ", "q2"))
        // A replay is quiet whenever a notice of the errand is up.
        assertTrue(repeat("q1", "q2", null))
        assertFalse(repeat("q1", null, null))

        // A summary still goes by its tag alone.
        val summary = LocalNotices.summaryTag(NotifyEvent.SUMMARY, "rec_demo_1")
        fun again(posted: String?) = LocalNotices.isRepeat(NotifyEvent.SUMMARY, summary, "", posted, seen)
        assertFalse(again(null))
        assertTrue(again(null))
        assertTrue(LocalNotices.isRepeat(NotifyEvent.SUMMARY, summary, "", "", NotifyRules.AlertedTags()))
    }
}
