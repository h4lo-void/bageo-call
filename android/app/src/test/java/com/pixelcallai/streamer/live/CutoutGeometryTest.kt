// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Fallback floating capsule geometry. Never overlaps the status bar or camera cutout
 * (Android 16 uses the native status-bar Live Update chip instead).
 */
class CutoutGeometryTest {
    // A 1080 x 2424 phone at 420 dpi, status bar 126 px.
    private fun phone(
        cutouts: List<PxRect>,
        rotation: Int = 0,
        sw: Int = 411,
        rtl: Boolean = false,
        waterfall: Int = 0,
        w: Int = 1080,
        h: Int = 2424,
    ) = GeometryInput(
        widthPx = w,
        heightPx = h,
        rotation = rotation,
        densityDpi = 420,
        smallestWidthDp = sw,
        statusBarPx = 126,
        cutouts = cutouts,
        waterfallLeft = waterfall,
        waterfallRight = waterfall,
        cornerRadii = listOf(0, 0, 0, 0),
        isRtl = rtl,
    )

    private val dp = { v: Int -> CutoutGeometry.dp(v, 420) }
    private val hole = PxRect(500, 0, 580, 110)

    @Test
    fun centre_hole_places_fallback_capsule_below_status_bar_without_overlap() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(540, p.capsule.centerX)
        assertEquals(126 + dp(8), p.capsule.top)
        assertTrue(p.capsule.top >= 126)
        assertTrue(p.capsule.top >= hole.bottom)
        assertFalse(p.squareTop)
        assertNull(p.cutout)
        assertTrue(p.lead.left < p.trail.left)
    }

    @Test
    fun right_to_left_mirrors_the_row_in_absolute_pixels() {
        val ltr = CutoutGeometry.place(phone(listOf(hole)))
        val rtl = CutoutGeometry.place(phone(listOf(hole), rtl = true))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, rtl.mode)
        assertEquals(ltr.capsule, rtl.capsule)
        // Who is on the right, wave and timer on the left.
        assertTrue(rtl.lead.left >= rtl.trail.right)
        assertTrue(rtl.lead.left > rtl.trail.left)
        assertEquals(ltr.lead.width, rtl.lead.width)
        assertEquals(ltr.trail.width, rtl.trail.width)
    }

    @Test
    fun corner_camera_floats_below_the_status_bar_in_the_middle() {
        val p = CutoutGeometry.place(phone(listOf(PxRect(30, 0, 150, 110))))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(126 + dp(8), p.capsule.top)
        assertEquals(540, p.capsule.centerX)
        assertNull(p.cutout)
    }

    @Test
    fun tall_notch_pushes_capsule_below_the_notch_edge() {
        val tall = PxRect(490, 0, 590, 250)
        val p = CutoutGeometry.place(phone(listOf(tall)))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(tall.bottom + dp(8), p.capsule.top)
        assertTrue(p.capsule.top >= tall.bottom)
        assertFalse(p.squareTop)
    }

    @Test
    fun double_cutout_uses_the_one_at_the_top() {
        val top = PxRect(490, 0, 590, 250)
        val bottom = PxRect(490, 2424 - 250, 590, 2424)
        val p = CutoutGeometry.place(phone(listOf(bottom, top)))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(top.bottom + dp(8), p.capsule.top)
    }

    @Test
    fun waterfall_edges_add_to_the_side_margins() {
        val plain = CutoutGeometry.place(phone(listOf(hole)))
        val curved = CutoutGeometry.place(phone(listOf(hole), waterfall = 60))
        assertEquals(plain.safe.left + 60, curved.safe.left)
        assertEquals(plain.safe.right - 60, curved.safe.right)
        val noHole = CutoutGeometry.place(phone(emptyList(), waterfall = 60))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, noHole.mode)
        assertTrue(noHole.capsule.right <= 1080 - 60)
    }

    @Test
    fun tablet_landscape_and_unfolded_use_the_corner_card_below_status_bar() {
        val tablet = CutoutGeometry.place(phone(listOf(hole), sw = 800, w = 2560, h = 1600))
        assertEquals(PlacementMode.FLOATING_CARD, tablet.mode)
        assertTrue(tablet.capsule.width <= dp(320))
        assertEquals(126 + dp(12), tablet.capsule.top)
        assertTrue(tablet.capsule.left > 2560 / 2)

        val land = CutoutGeometry.place(phone(listOf(PxRect(0, 1157, 110, 1267)), rotation = 90, w = 2424, h = 1080))
        assertEquals(PlacementMode.FLOATING_CARD, land.mode)
        assertTrue(land.capsule.top >= 126 + dp(8))

        val unfolded = CutoutGeometry.place(phone(listOf(hole), sw = 673, w = 2208, h = 1840))
        assertEquals(PlacementMode.FLOATING_CARD, unfolded.mode)

        val rtl = CutoutGeometry.place(phone(emptyList(), sw = 800, w = 2560, h = 1600, rtl = true))
        assertEquals(rtl.safe.left, rtl.capsule.left)
        assertEquals(rtl.safe.left, rtl.card.left)
    }

    @Test
    fun upside_down_cutout_at_the_bottom_is_ignored() {
        val p = CutoutGeometry.place(phone(listOf(PxRect(500, 2424 - 110, 580, 2424)), rotation = 180))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(126 + dp(8), p.capsule.top)
    }

    @Test
    fun card_is_wider_than_the_capsule_and_stays_on_screen() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        assertEquals(minOf(1080 - 2 * p.safe.left, dp(380)), p.card.width)
        assertEquals(p.capsule.top, p.card.top)
        assertTrue(p.card.height <= (2424 * 0.65).toInt() + 1)
        assertTrue(p.card.left >= p.safe.left && p.card.right <= p.safe.right)
    }

    @Test
    fun drag_is_clamped_below_status_bar_and_survives_rotation_as_a_ratio() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        val (xTop, yTop) = CutoutGeometry.clampDragged(-500, -100, p.capsule.width, p.capsule.height, p, 2424)
        assertEquals(p.safe.left, xTop)
        assertEquals(p.safe.top, yTop)
        assertTrue(yTop >= 126 + dp(8))

        val (_, yBot) = CutoutGeometry.clampDragged(0, 5000, p.capsule.width, p.capsule.height, p, 2424)
        assertEquals(2424 - p.capsule.height, yBot)

        val (rx, ry) = CutoutGeometry.toRatio(300, 600, 200, 1080, 2424)
        val (bx, by) = CutoutGeometry.fromRatio(rx, ry, 200, 80, p, 1080, 2424)
        assertEquals(300, bx)
        assertEquals(600, by)
    }

    @Test
    fun keyboard_shrinks_the_card_then_moves_it_up() {
        assertEquals(100 to 800, CutoutGeometry.fitAboveIme(100, 800, 0, 20, 400, 0))
        assertEquals(100 to 800, CutoutGeometry.fitAboveIme(100, 800, 2000, 20, 400, 0))
        assertEquals(100 to 580, CutoutGeometry.fitAboveIme(100, 800, 700, 20, 400, 0))
        val (top, height) = CutoutGeometry.fitAboveIme(300, 800, 600, 20, 400, 0)
        assertEquals(180, top)
        assertEquals(400, height)
    }
}
