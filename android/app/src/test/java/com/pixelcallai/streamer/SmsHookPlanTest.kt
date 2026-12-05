// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import com.pixelcallai.streamer.SmsHookPlan.Cls
import com.pixelcallai.streamer.SmsHookPlan.Locked
import com.pixelcallai.streamer.SmsHookPlan.Method
import com.pixelcallai.streamer.SmsHookPlan.State
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The methods of InboundSmsHandler as AOSP declares them on each Android version (from the
 * AOSP sources on android.googlesource.com: android-10.0.0_r47, android-11.0.0_r48 and the
 * android12-release to android16-release branches), and as brand systems seen on our own
 * phones change them. Only the parameter types are written here, as `Class.getName()` gives
 * them; no AOSP code. A brand class name under com.example is made up for a test.
 */
class SmsHookPlanTest {
    private val base = "com.android.internal.telephony.InboundSmsHandler"
    private val tracker = "com.android.internal.telephony.InboundSmsTracker"
    private val receiver = "$base\$SmsBroadcastReceiver"
    private val intent = "android.content.Intent"
    private val string = "java.lang.String"
    private val bundle = "android.os.Bundle"
    private val user = "android.os.UserHandle"
    private val br = "android.content.BroadcastReceiver"
    private val list = "java.util.List"
    private val pdus = "[[B"

    private fun m(name: String, ret: String, vararg params: String, static: Boolean = false, abstract: Boolean = false) =
        Method(name, params.toList(), ret, static, abstract)

    // Common to every version.
    private val processMessagePart = m("processMessagePart", "boolean", tracker)
    private val unrelated = listOf(
        m("deleteFromRawTable", "void", string, "[Ljava.lang.String;", "int"),
        m("showNewMessageNotification", "void"),
        m("isMainUserUnlocked", "boolean"),
        m("addTrackerToRawTable", "int", tracker, "boolean"),
    )

    /** Android 10 (API 29), first release: dispatchIntent with an int app op, filterSms with no block flag. */
    private fun aosp10(securityUpdate: Boolean = false) = listOf(
        Cls(base, unrelated + listOf(
            processMessagePart,
            if (securityUpdate) m("dispatchIntent", "void", intent, string, "int", bundle, br, user, "int")
            else m("dispatchIntent", "void", intent, string, "int", bundle, br, user),
            m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean"),
            m("processMessagePartWithUserLocked", "boolean", tracker, pdus, "int", receiver),
            m("dispatchSmsDeliveryIntent", "void", pdus, string, "int", receiver, "boolean"),
        ), base = true),
        Cls("com.android.internal.telephony.gsm.GsmInboundSmsHandler", emptyList()),
    )

    /** Android 11 (API 30): filterSms gets a block flag, but the before-unlock call passes false. */
    private fun aosp11() = listOf(
        Cls(base, unrelated + listOf(
            processMessagePart,
            m("dispatchIntent", "void", intent, string, string, bundle, br, user, "int"),
            m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean"),
            m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean", list, static = true),
            m("processMessagePartWithUserLocked", "boolean", tracker, pdus, "int", receiver),
            m("dispatchSmsDeliveryIntent", "void", pdus, string, "int", receiver, "boolean", "int", "long"),
        ), base = true),
    )

    /** Android 12 to 16 (API 31 to 36), Pixel 7, 7a and 9 on Android 16 included. */
    private fun aosp12to16(staticFilter: Boolean = true) = listOf(
        Cls(base, unrelated + listOf(
            processMessagePart,
            m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"),
            m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean"),
            m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean", list, static = staticFilter),
            m("processMessagePartWithUserLocked", "boolean", tracker, pdus, "int", receiver, "boolean"),
            m("dispatchSmsDeliveryIntent", "void", pdus, string, "int", receiver, "boolean", "int", "long"),
        ), base = true),
        Cls("com.android.internal.telephony.gsm.GsmInboundSmsHandler", emptyList()),
        Cls("com.android.internal.telephony.cdma.CdmaInboundSmsHandler", emptyList()),
    )

    /**
     * Redmi K60 Ultra, HyperOS 1.0 on Android 14 (MediaTek), as its status file listed it: the
     * MediaTek Gsm and Cdma handlers each override dispatchIntent (an override has the base types).
     */
    private fun hyperOs14() = aosp12to16() + listOf(
        Cls("com.mediatek.internal.telephony.cdma.MtkCdmaInboundSmsHandler", listOf(m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"))),
        Cls("com.mediatek.internal.telephony.gsm.MtkGsmInboundSmsHandler", listOf(m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"))),
    )

    @Test
    fun pixel_on_android_16_hooks_dispatch_and_both_filters_and_reads_the_block_flag() {
        for (sdk in 31..36) {
            val p = SmsHookPlan.plan(aosp12to16(), sdk)
            assertEquals(listOf("InboundSmsHandler.dispatchIntent(7)"), p.dispatch.map { it.method.label(it.cls) })
            assertEquals(Locked.FILTER, p.lockedKind)
            assertEquals(listOf(6, 7), p.locked.map { it.method.params.size })
            assertTrue("API $sdk passes the block decision", p.blockInArgs)
            assertTrue(p.overrides.isEmpty())
            assertEquals(State.LIVE to "ok", SmsHookPlan.state(p, queueOk = true, blockCheck = null))
        }
    }

    @Test
    fun hyperos_hooks_the_mediatek_override_as_a_fallback_and_keeps_the_aosp_filter() {
        val p = SmsHookPlan.plan(hyperOs14(), 34)
        assertEquals(
            listOf(
                "InboundSmsHandler.dispatchIntent(7)" to true,
                "MtkCdmaInboundSmsHandler.dispatchIntent(7)" to false,
                "MtkGsmInboundSmsHandler.dispatchIntent(7)" to false,
            ),
            p.dispatch.map { it.method.label(it.cls) to it.base },
        )
        assertEquals(listOf("MtkCdmaInboundSmsHandler.dispatchIntent(7)", "MtkGsmInboundSmsHandler.dispatchIntent(7)"), p.overrides)
        assertEquals(Locked.FILTER, p.lockedKind)
        assertEquals(2, p.locked.size)
        assertTrue(p.blockInArgs)
        assertEquals(State.LIVE, SmsHookPlan.state(p, true, null).first)
    }

    @Test
    fun android_10_and_11_check_blocked_numbers_themselves() {
        for (classes in listOf(aosp10(), aosp10(securityUpdate = true), aosp11())) {
            val sdk = if (classes == aosp11()) 30 else 29
            val p = SmsHookPlan.plan(classes, sdk)
            assertEquals(1, p.dispatch.size)
            assertEquals("dispatchIntent", p.dispatch[0].method.name)
            assertEquals(Locked.FILTER, p.lockedKind)
            assertFalse("API $sdk: no usable block flag", p.blockInArgs)
            // Until the blocked numbers could be read, texts wait for the unlock.
            assertEquals(State.UNLOCKED to "block_unknown", SmsHookPlan.state(p, true, null))
            assertEquals(State.UNLOCKED to "block_unknown", SmsHookPlan.state(p, true, false))
            assertEquals(State.LIVE to "ok", SmsHookPlan.state(p, true, true))
        }
        // A later Android 10 update added an int to dispatchIntent: still found.
        assertEquals(7, SmsHookPlan.plan(aosp10(securityUpdate = true), 29).dispatch[0].method.params.size)
    }

    @Test
    fun an_android_11_rom_reporting_a_newer_level_still_trusts_only_a_real_flag() {
        // Android 10 shape on a ROM that says 31: one boolean, no block flag to read.
        val p = SmsHookPlan.plan(aosp10(), 31)
        assertFalse(p.blockInArgs)
    }

    @Test
    fun a_renamed_filter_is_found_by_its_shape() {
        val classes = listOf(
            Cls(base, unrelated + listOf(
                processMessagePart,
                m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"),
                m("a", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean"),
                m("processMessagePartWithUserLocked", "boolean", tracker, pdus, "int", receiver, "boolean"),
            ), base = true),
        )
        val p = SmsHookPlan.plan(classes, 34)
        assertEquals(Locked.FILTER, p.lockedKind)
        assertEquals(listOf("a"), p.locked.map { it.method.name })
    }

    @Test
    fun without_a_filter_the_user_locked_step_is_hooked() {
        for ((params, sdk, flag) in listOf(
            Triple(listOf(tracker, pdus, "int", receiver), 29, false),
            Triple(listOf(tracker, pdus, "int", receiver, "boolean"), 33, true),
        )) {
            val classes = listOf(
                Cls(base, listOf(
                    processMessagePart,
                    m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"),
                    Method("processMessagePartWithUserLocked", params, "boolean"),
                ), base = true),
            )
            val p = SmsHookPlan.plan(classes, sdk)
            assertEquals(Locked.USER_LOCKED, p.lockedKind)
            assertEquals(1, p.locked.size)
            assertEquals(flag, p.blockInArgs)
        }
    }

    @Test
    fun nothing_for_before_the_unlock_means_only_after_it() {
        val classes = listOf(
            Cls(base, listOf(processMessagePart, m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int")), base = true),
        )
        val p = SmsHookPlan.plan(classes, 35)
        assertEquals(Locked.NONE, p.lockedKind)
        assertTrue(p.locked.isEmpty())
        assertEquals(State.UNLOCKED to "no_locked_hook", SmsHookPlan.state(p, true, null))
    }

    @Test
    fun without_dispatchIntent_the_delivery_step_or_processMessagePart_is_used() {
        val delivery = listOf(
            Cls(base, listOf(
                processMessagePart,
                m("dispatchSmsDeliveryIntent", "void", pdus, string, "int", receiver, "boolean", "int", "long"),
                m("filterSms", "boolean", pdus, "int", tracker, receiver, "boolean", "boolean"),
            ), base = true),
        )
        assertEquals(listOf("dispatchSmsDeliveryIntent"), SmsHookPlan.plan(delivery, 34).dispatch.map { it.method.name })
        val renamedDelivery = listOf(
            Cls(base, listOf(processMessagePart, m("dispatchSmsDelivery", "void", pdus, string, "int", receiver, "boolean")), base = true),
        )
        assertEquals(listOf("dispatchSmsDelivery"), SmsHookPlan.plan(renamedDelivery, 34).dispatch.map { it.method.name })
        val onlyPart = listOf(Cls(base, listOf(processMessagePart), base = true))
        assertEquals(listOf("processMessagePart"), SmsHookPlan.plan(onlyPart, 34).dispatch.map { it.method.name })
    }

    @Test
    fun an_abstract_base_method_is_left_to_the_subclass_that_implements_it() {
        val classes = listOf(
            Cls(base, listOf(processMessagePart, m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int", abstract = true)), base = true),
            Cls("com.example.telephony.BrandInboundSmsHandler", listOf(m("dispatchIntent", "void", intent, string, string, bundle, receiver, user, "int"))),
        )
        val p = SmsHookPlan.plan(classes, 34)
        assertEquals(listOf("BrandInboundSmsHandler" to false), p.dispatch.map { it.cls.substringAfterLast('.') to it.base })
    }

    @Test
    fun a_phone_with_no_known_step_is_off_and_a_queue_that_cannot_be_written_too() {
        val none = SmsHookPlan.plan(listOf(Cls(base, unrelated, base = true)), 33)
        assertEquals(State.OFF to "no_hook_point", SmsHookPlan.state(none, true, true))
        val p = SmsHookPlan.plan(aosp12to16(), 36)
        assertEquals(State.OFF to "queue", SmsHookPlan.state(p, queueOk = false, blockCheck = true))
    }

    @Test
    fun the_tracker_is_known_by_its_class_name_in_any_package() {
        assertTrue(SmsHookPlan.isTracker(tracker))
        assertTrue(SmsHookPlan.isTracker("com.mediatek.internal.telephony.MtkInboundSmsTracker"))
        assertTrue(SmsHookPlan.isTracker("com.android.internal.telephony.InboundSmsHandler\$InboundSmsTracker"))
        assertFalse(SmsHookPlan.isTracker("com.android.internal.telephony.InboundSmsHandler"))
    }

    // --- one finished before-unlock call ---------------------------------------------------

    private class InboundSmsTracker
    private class SmsBroadcastReceiver

    private val part1 = byteArrayOf(0x07, 0x91.toByte(), 0x11, 0x22)
    private val part2 = byteArrayOf(0x44, 0x0b, 0x7f, 0x00)

    /** filterSms(pdus, destPort, tracker, receiver, userUnlocked, block, filters) */
    private fun filter(
        pdus: Array<ByteArray>,
        port: Int = SmsCapture.NO_PORT,
        unlocked: Boolean = false,
        block: Boolean = false,
    ): Array<Any?> = arrayOf(pdus, port, InboundSmsTracker(), SmsBroadcastReceiver(), unlocked, block, emptyList<Any>())

    @Test
    fun a_text_kept_before_the_unlock_is_taken_whole() {
        val got = SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1, part2)), false, true)!!
        assertEquals(2, got.pdus.size)
        assertArrayEquals(part1, got.pdus[0])
        assertArrayEquals(part2, got.pdus[1])
        assertEquals(false, got.blocked)
    }

    @Test
    fun after_the_unlock_the_dispatch_takes_it_instead() {
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1), unlocked = true), false, true))
    }

    @Test
    fun a_text_a_filter_took_is_not_taken() {
        // A carrier app still deciding, a visual voicemail or a missed-call notice.
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1)), true, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1)), null, true))
    }

    @Test
    fun a_blocked_sender_is_not_taken_when_the_call_says_so() {
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1), block = true), false, true))
    }

    @Test
    fun data_texts_and_wap_push_are_not_taken() {
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1), port = 2948), false, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, filter(arrayOf(part1), port = 16999), false, true))
    }

    @Test
    fun without_a_trusted_flag_the_hook_has_to_ask_itself() {
        // Android 10: five parameters.
        val old = arrayOf<Any?>(arrayOf(part1), SmsCapture.NO_PORT, InboundSmsTracker(), SmsBroadcastReceiver(), false)
        assertNull(SmsHookPlan.kept(Locked.FILTER, old, false, false)!!.blocked)
        // Android 11: a block flag, always false before the unlock, so not to be believed.
        val eleven = filter(arrayOf(part1), block = false)
        assertNull(SmsHookPlan.kept(Locked.FILTER, eleven, false, false)!!.blocked)
        assertEquals(false, SmsHookPlan.kept(Locked.FILTER, eleven, false, true)!!.blocked)
    }

    @Test
    fun the_user_locked_step_reads_its_only_flag_as_block() {
        // processMessagePartWithUserLocked(tracker, pdus, destPort, receiver, block)
        val args = { block: Boolean -> arrayOf<Any?>(InboundSmsTracker(), arrayOf(part1), SmsCapture.NO_PORT, SmsBroadcastReceiver(), block) }
        assertEquals(false, SmsHookPlan.kept(Locked.USER_LOCKED, args(false), false, true)!!.blocked)
        assertNull(SmsHookPlan.kept(Locked.USER_LOCKED, args(true), false, true))
        assertNull("a filter took it", SmsHookPlan.kept(Locked.USER_LOCKED, args(false), true, true))
        val old = arrayOf<Any?>(InboundSmsTracker(), arrayOf(part1), SmsCapture.NO_PORT, SmsBroadcastReceiver())
        assertNull(SmsHookPlan.kept(Locked.USER_LOCKED, old, false, false)!!.blocked)
        val wap = arrayOf<Any?>(InboundSmsTracker(), arrayOf(part1), 2948, SmsBroadcastReceiver())
        assertNull(SmsHookPlan.kept(Locked.USER_LOCKED, wap, false, false))
    }

    @Test
    fun calls_that_do_not_look_like_a_before_unlock_step_are_ignored() {
        assertNull(SmsHookPlan.kept(Locked.FILTER, null, false, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, arrayOf(), false, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, arrayOf(emptyArray<ByteArray>(), -1, false, false), false, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, arrayOf(arrayOf("x"), -1, false, false), false, true))
        assertNull(SmsHookPlan.kept(Locked.FILTER, arrayOf(arrayOf(part1), -1), false, true))
        assertNull(SmsHookPlan.kept(Locked.NONE, filter(arrayOf(part1)), false, true))
    }
}
