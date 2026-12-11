// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Made-up screen shapes, one per cutout kind. No device names: the rules only
 * look at the cutout's size and place.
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
    fun centre_hole_wraps_the_camera_with_text_left_and_wave_right() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        assertEquals(PlacementMode.AROUND_CUTOUT, p.mode)
        assertEquals(hole.centerX, p.capsule.centerX)
        assertEquals(dp(4), p.capsule.top)
        assertTrue(p.capsule.bottom >= hole.bottom + dp(4))
        assertTrue(p.capsule.width >= dp(160))
        assertTrue(p.capsule.width <= minOf((1080 * 0.62).toInt(), dp(280)))
        // Text stays at least half the camera plus 6 dp away from its centre.
        val gap = hole.width / 2 + dp(6)
        assertTrue(p.lead.right <= hole.centerX - gap)
        assertTrue(p.trail.left >= hole.centerX + gap)
        assertTrue(p.lead.left < p.trail.left)
        assertEquals(hole, p.cutout)
    }

    @Test
    fun right_to_left_mirrors_the_row_in_absolute_pixels() {
        val ltr = CutoutGeometry.place(phone(listOf(hole)))
        val rtl = CutoutGeometry.place(phone(listOf(hole), rtl = true))
        assertEquals(PlacementMode.AROUND_CUTOUT, rtl.mode)
        assertEquals(ltr.capsule, rtl.capsule)
        // Who is on the right of the camera, wave and timer on the left.
        assertTrue(rtl.lead.left > hole.centerX)
        assertTrue(rtl.trail.right < hole.centerX)
        assertEquals(ltr.lead, rtl.trail)
        assertEquals(ltr.trail, rtl.lead)
    }

    @Test
    fun corner_camera_floats_below_the_status_bar_in_the_middle() {
        val p = CutoutGeometry.place(phone(listOf(PxRect(30, 0, 150, 110))))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(126 + dp(4), p.capsule.top)
        assertEquals(540, p.capsule.centerX)
        assertNull(p.cutout)
    }

    @Test
    fun off_centre_by_fifteen_percent_falls_back_below_the_status_bar() {
        val cx = 540 + (1080 * 0.15).toInt()
        val p = CutoutGeometry.place(phone(listOf(PxRect(cx - 40, 0, cx + 40, 110))))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
        assertEquals(540, p.capsule.centerX)
    }

    @Test
    fun tall_narrow_cutout_grows_from_its_lower_edge() {
        val tall = PxRect(490, 0, 590, 250)
        val p = CutoutGeometry.place(phone(listOf(tall)))
        assertEquals(PlacementMode.FROM_NOTCH, p.mode)
        assertEquals(tall.bottom - dp(1), p.capsule.top)
        assertTrue(p.squareTop)
        assertTrue(p.capsule.width >= dp(160))
        assertEquals(tall.centerX, p.capsule.centerX)
    }

    @Test
    fun wide_notch_grows_from_the_notch_with_24dp_more_width() {
        val notch = PxRect(340, 0, 740, 90)
        val p = CutoutGeometry.place(phone(listOf(notch)))
        assertEquals(PlacementMode.FROM_NOTCH, p.mode)
        assertEquals(notch.width + dp(24), p.capsule.width)
        assertEquals(notch.bottom - dp(1), p.capsule.top)
    }

    @Test
    fun double_cutout_uses_the_one_at_the_top() {
        val top = PxRect(490, 0, 590, 250)
        val bottom = PxRect(490, 2424 - 250, 590, 2424)
        val p = CutoutGeometry.place(phone(listOf(bottom, top)))
        assertEquals(PlacementMode.FROM_NOTCH, p.mode)
        assertEquals(top.bottom - dp(1), p.capsule.top)
    }

    @Test
    fun waterfall_edges_add_to_the_side_margins() {
        val plain = CutoutGeometry.place(phone(listOf(hole)))
        val curved = CutoutGeometry.place(phone(listOf(hole), waterfall = 60))
        assertEquals(plain.safe.left + 60, curved.safe.left)
        assertEquals(plain.safe.right - 60, curved.safe.right)
        // No camera hole at all: the floating card keeps clear of the curved edge.
        val noHole = CutoutGeometry.place(phone(emptyList(), waterfall = 60))
        assertEquals(PlacementMode.FLOATING_CARD, noHole.mode)
        assertTrue(noHole.capsule.right <= 1080 - 60)
    }

    @Test
    fun tablet_landscape_unfolded_and_no_cutout_use_the_corner_card() {
        val tablet = CutoutGeometry.place(phone(listOf(hole), sw = 800, w = 2560, h = 1600))
        assertEquals(PlacementMode.FLOATING_CARD, tablet.mode)
        assertTrue(tablet.capsule.width <= dp(320))
        assertEquals(126 + dp(12), tablet.capsule.top)
        assertTrue(tablet.capsule.left > 2560 / 2)

        val land = CutoutGeometry.place(phone(listOf(PxRect(0, 1157, 110, 1267)), rotation = 90, w = 2424, h = 1080))
        assertEquals(PlacementMode.FLOATING_CARD, land.mode)

        val unfolded = CutoutGeometry.place(phone(listOf(hole), sw = 673, w = 2208, h = 1840))
        assertEquals(PlacementMode.FLOATING_CARD, unfolded.mode)

        val none = CutoutGeometry.place(phone(emptyList()))
        assertEquals(PlacementMode.FLOATING_CARD, none.mode)
        assertTrue(none.capsule.right <= none.safe.right)

        val rtl = CutoutGeometry.place(phone(emptyList(), rtl = true))
        assertEquals(rtl.safe.left, rtl.capsule.left)
        assertEquals(rtl.safe.left, rtl.card.left)
    }

    @Test
    fun upside_down_cutout_at_the_bottom_is_ignored() {
        val p = CutoutGeometry.place(phone(listOf(PxRect(500, 2424 - 110, 580, 2424)), rotation = 180))
        assertEquals(PlacementMode.FLOATING_CARD, p.mode)
    }

    @Test
    fun cutout_not_touching_the_top_is_not_wrapped() {
        val p = CutoutGeometry.place(phone(listOf(PxRect(500, 90, 580, 170))))
        assertEquals(PlacementMode.BELOW_STATUS_BAR, p.mode)
    }

    @Test
    fun card_is_wider_than_the_capsule_and_stays_on_screen() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        assertEquals(minOf(1080 - 2 * p.safe.left, dp(360)), p.card.width)
        assertEquals(p.capsule.top, p.card.top)
        assertTrue(p.card.height <= (2424 * 0.6).toInt() + 1)
        assertTrue(p.card.left >= p.safe.left && p.card.right <= p.safe.right)
    }

    @Test
    fun drag_is_clamped_and_survives_rotation_as_a_ratio() {
        val p = CutoutGeometry.place(phone(listOf(hole)))
        val (x, y) = CutoutGeometry.clampDragged(-500, 5000, p.capsule.width, p.capsule.height, p, 2424)
        assertEquals(p.safe.left, x)
        assertEquals(2424 - p.capsule.height, y)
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
