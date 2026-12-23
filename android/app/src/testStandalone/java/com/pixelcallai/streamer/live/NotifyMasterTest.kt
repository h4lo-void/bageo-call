// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** "All phone notifications": off silences everything but the calls that ring the owner, changing no setting. */
class NotifyMasterTest {
    private fun changedKv(): MemoryNotifyKv {
        val kv = MemoryNotifyKv()
        for (e in NotifyEvent.entries) {
            val k = NotifyDefaults.eventKey(e)
            assertTrue(NotifySettingsStore.set(kv, k, "style", "banner"))
            assertTrue(NotifySettingsStore.set(kv, k, "sound", "on"))
            assertTrue(NotifySettingsStore.set(kv, k, "vibrate", "on"))
        }
        assertTrue(NotifySettingsStore.set(kv, "reminder", "on", "false"))
        assertTrue(NotifySettingsStore.set(kv, "ring_preview", "on", "true"))
        return kv
    }

    private val ringing = listOf(NotifyEvent.IMPORTANT_CALL, NotifyEvent.URGENT)

    @Test
    fun on_by_default_and_for_settings_an_older_version_wrote() {
        assertTrue(NotifySettingsStore.allOn(MemoryNotifyKv()))
        assertTrue(NotifySettingsStore.load(MemoryNotifyKv()).allOn)
        val old = changedKv()
        assertTrue(NotifySettingsStore.allOn(old))
        NotifySettingsStore.migrateLegacy(old, false)
        assertTrue(NotifySettingsStore.load(old).allOn)
    }

    @Test
    fun off_silences_the_other_events_and_keeps_each_setting_for_when_it_is_on_again() {
        val kv = changedKv()
        val before = NotifySettingsStore.load(kv)
        val keys = kv.map.toMap()

        assertTrue(NotifySettingsStore.set(kv, "all", "on", "false"))
        assertFalse(NotifySettingsStore.allOn(kv))
        assertEquals(keys + ("n.all.on" to "false"), kv.map.toMap())
        for (e in NotifyEvent.entries) {
            val own = before.events.getValue(e)
            val now = if (e in ringing) own else own.copy(on = false)
            assertEquals(e.name, now, NotifySettingsStore.effective(kv, e))
            assertEquals(e.name, own, NotifySettingsStore.event(kv, e))
        }

        assertTrue(NotifySettingsStore.set(kv, "all", "on", "true"))
        assertEquals(before, NotifySettingsStore.load(kv))
        for (e in NotifyEvent.entries) {
            assertEquals(e.name, before.events.getValue(e), NotifySettingsStore.effective(kv, e))
        }
    }

    @Test
    fun off_still_rings_for_a_call_the_owner_is_to_take() {
        val kv = changedKv()
        for (e in ringing) assertTrue(NotifySettingsStore.set(kv, NotifyDefaults.eventKey(e), "style", "full"))
        fun plan(e: NotifyEvent) = NotifyRules.ownerAlert(
            e == NotifyEvent.URGENT, NotifySettingsStore.effective(kv, e), screenLocked = true,
        )
        val whileOn = ringing.map(::plan)

        NotifySettingsStore.set(kv, "all", "on", "false")
        assertEquals(whileOn, ringing.map(::plan))
        for (p in ringing.map(::plan)) {
            assertTrue(p.ring && p.vibrate && p.notice && p.fullScreen && p.launchScreen)
            assertFalse(p.declineUrgent || p.quietNotice)
        }

        // Switched off by the owner under its own row: as before.
        for (e in ringing) assertTrue(NotifySettingsStore.set(kv, NotifyDefaults.eventKey(e), "on", "false"))
        val important = plan(NotifyEvent.IMPORTANT_CALL)
        assertFalse(important.ring || important.vibrate || important.launchScreen)
        assertTrue(important.quietNotice)
        val urgent = plan(NotifyEvent.URGENT)
        assertTrue(urgent.declineUrgent)
        assertFalse(urgent.ring || urgent.notice)
    }

    @Test
    fun off_means_no_alert_and_no_card_for_the_rest() {
        val kv = changedKv()
        NotifySettingsStore.set(kv, "all", "on", "false")

        val live = NotifyRules.liveAlert(
            NotifySettingsStore.effective(kv, NotifyEvent.AI_LIVE),
            firstPublish = true, screenShowing = false, ownerOnCall = false, canFullScreen = true,
            inCall = true, dailySound = true,
        )
        assertEquals(LiveAlert.NONE, live)
        // An AI call leaves only the service's own plain notice.
        assertTrue(NotifyRules.hideAiLiveNotice(true, NotifySettingsStore.effective(kv, NotifyEvent.AI_LIVE).on))
        assertFalse(
            NotifyRules.scamAlertInCall(
                "scam", released = false, callActive = true, ownerHandling = false,
                callId = "demo-a", alertedCallId = null,
                scamOn = NotifySettingsStore.effective(kv, NotifyEvent.SCAM).on,
            ),
        )
    }

    @Test
    fun only_an_on_off_value_is_accepted() {
        val kv = MemoryNotifyKv()
        assertFalse(NotifySettingsStore.set(kv, "all", "style", "banner"))
        assertFalse(NotifySettingsStore.set(kv, "all", "on", "maybe"))
        assertTrue(kv.map.isEmpty())
    }

    @Test
    fun the_page_reads_the_switch_and_keeps_each_events_own_value() {
        val kv = MemoryNotifyKv()
        NotifySettingsStore.set(kv, "all", "on", "false")
        val diag = NotifyDiagnostics(
            true, false, "normal", dailySound = true, aiMode = true,
            channels = NotifyEvent.entries.associateWith { ChannelDiag("c", blocked = false, popBlocked = false, soundOff = false) },
        )
        val json = NotifySettingsCodec.encodeJson(NotifySettingsStore.load(kv), true, false, true, 35, diag)
        val root = (LiveJson.parse(json) as LiveJson.Obj).map
        assertFalse((root["all_on"] as LiveJson.Bool).value)
        for (e in NotifyEvent.entries) {
            val m = ((root["events"] as LiveJson.Obj).map[NotifyDefaults.eventKey(e)] as LiveJson.Obj).map
            assertTrue(e.name, (m["on"] as LiveJson.Bool).value)
            val style = (m["effective_style"] as LiveJson.Str).value
            assertEquals(e.name, e !in ringing, style == "off")
        }
    }
}
