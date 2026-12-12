// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Absolute screen rectangle in pixels. */
data class PxRect(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    val width: Int get() = right - left
    val height: Int get() = bottom - top
    val centerX: Int get() = (left + right) / 2

    fun offsetTo(x: Int, y: Int): PxRect = PxRect(x, y, x + width, y + height)

    override fun toString(): String = "[$left,$top][$right,$bottom]"
}

enum class PlacementMode { FLOATING_CARD, AROUND_CUTOUT, FROM_NOTCH, BELOW_STATUS_BAR }

/**
 * What the screen looks like right now. Built from DisplayCutout, RoundedCorner,
 * the status bar inset and the display metrics; never from a device list.
 * [rotation] is in degrees (0, 90, 180, 270). [cornerRadii] is top-left,
 * top-right, bottom-right, bottom-left in px (0 when the system does not say).
 */
data class GeometryInput(
    val widthPx: Int,
    val heightPx: Int,
    val rotation: Int,
    val densityDpi: Int,
    val smallestWidthDp: Int,
    val statusBarPx: Int,
    val cutouts: List<PxRect>,
    val waterfallLeft: Int = 0,
    val waterfallTop: Int = 0,
    val waterfallRight: Int = 0,
    val cornerRadii: List<Int> = listOf(0, 0, 0, 0),
    val isRtl: Boolean = false,
)

/**
 * Where the capsule goes. All coordinates are absolute px (Gravity.TOP|LEFT),
 * mirrored for right-to-left already. [lead] holds who is calling, [trail]
 * holds the wave and the timer; in [PlacementMode.AROUND_CUTOUT] the camera
 * sits between them. [card] is the expanded card at its tallest.
 */
data class Placement(
    val mode: PlacementMode,
    val capsule: PxRect,
    val lead: PxRect,
    val trail: PxRect,
    val squareTop: Boolean,
    val card: PxRect,
    val safe: PxRect,
    val cutout: PxRect?,
)

object CutoutGeometry {
    private const val TABLET_SW_DP = 600
    private const val CENTER_NEAR = 0.08
    private const val CENTER_FAR = 0.25
    private const val SMALL_WIDTH = 0.12
    private const val SMALL_HEIGHT_OF_BAR = 1.5

    fun dp(value: Int, dpi: Int): Int = (value * dpi / 160f).roundToInt()

    fun place(input: GeometryInput): Placement {
        val d = { v: Int -> dp(v, input.densityDpi) }
        val w = input.widthPx
        val h = input.heightPx
        val cornerTop = max(input.cornerRadii.getOrElse(0) { 0 }, input.cornerRadii.getOrElse(1) { 0 })
            .takeIf { it > 0 } ?: d(16)
        val marginLeft = max(cornerTop, d(8)) + input.waterfallLeft
        val marginRight = max(cornerTop, d(8)) + input.waterfallRight
        val safe = PxRect(marginLeft, input.waterfallTop, w - marginRight, h)
        val cardWidth = min(w - marginLeft - marginRight, d(360))
        val cardMaxHeight = (h * 0.6).roundToInt()

        val landscape = input.rotation == 90 || input.rotation == 270
        val cutout = chooseCutout(input)
        if (input.smallestWidthDp >= TABLET_SW_DP || landscape || cutout == null) {
            val width = min(d(260), w - marginLeft - marginRight)
            val height = d(44)
            val top = input.statusBarPx + d(12)
            val left = if (input.isRtl) marginLeft else w - marginRight - width
            val capsule = PxRect(left, top, left + width, top + height)
            val cardLeft = if (input.isRtl) marginLeft else w - marginRight - cardWidth
            return finish(PlacementMode.FLOATING_CARD, capsule, null, false, input, safe,
                PxRect(cardLeft, top, cardLeft + cardWidth, top + cardMaxHeight))
        }

        val off = abs(cutout.centerX - w / 2)
        val touchesTop = cutout.top <= max(input.statusBarPx / 2, d(8))
        val small = cutout.height <= input.statusBarPx * SMALL_HEIGHT_OF_BAR && cutout.width <= w * SMALL_WIDTH
        val mode = when {
            off > w * CENTER_FAR -> PlacementMode.BELOW_STATUS_BAR
            off <= w * CENTER_NEAR && touchesTop && small -> PlacementMode.AROUND_CUTOUT
            off <= w * CENTER_NEAR && touchesTop -> PlacementMode.FROM_NOTCH
            else -> PlacementMode.BELOW_STATUS_BAR
        }
        val maxWidth = w - marginLeft - marginRight
        val capsule = when (mode) {
            PlacementMode.AROUND_CUTOUT -> {
                val minW = max(cutout.width + 2 * d(56), d(160))
                val width = min(minW, min((w * 0.62).roundToInt(), d(280))).coerceAtMost(maxWidth)
                val top = d(4)
                val height = max(cutout.bottom + d(4) - top, d(32))
                centered(cutout.centerX, width, top, height, marginLeft, w - marginRight)
            }
            PlacementMode.FROM_NOTCH -> {
                // A tall, narrow notch would leave no room for who, wave and timer.
                val width = max(cutout.width + d(24), d(160)).coerceAtMost(maxWidth)
                val top = max(cutout.bottom - d(1), 0)
                centered(cutout.centerX, width, top, d(32), marginLeft, w - marginRight)
            }
            else -> {
                val width = min(d(240), maxWidth)
                centered(w / 2, width, input.statusBarPx + d(4), d(36), marginLeft, w - marginRight)
            }
        }
        val cardLeft = (capsule.centerX - cardWidth / 2).coerceIn(marginLeft, max(marginLeft, w - marginRight - cardWidth))
        val card = PxRect(cardLeft, capsule.top, cardLeft + cardWidth, capsule.top + cardMaxHeight)
        return finish(mode, capsule, cutout.takeIf { mode == PlacementMode.AROUND_CUTOUT }, mode == PlacementMode.FROM_NOTCH,
            input, safe, card)
    }

    /** Only cutouts in the top half matter; prefer those touching the top, then the one nearest the middle. */
    fun chooseCutout(input: GeometryInput): PxRect? {
        val w = input.widthPx
        val edge = max(input.statusBarPx / 2, dp(8, input.densityDpi))
        return input.cutouts
            .filter { it.width > 0 && it.height > 0 && it.top < input.heightPx / 2 }
            .sortedWith(compareBy<PxRect>({ if (it.top <= edge) 0 else 1 }, { abs(it.centerX - w / 2) }))
            .firstOrNull()
    }

    private fun centered(cx: Int, width: Int, top: Int, height: Int, minLeft: Int, maxRight: Int): PxRect {
        val left = (cx - width / 2).coerceIn(minLeft, max(minLeft, maxRight - width))
        return PxRect(left, top, left + width, top + height)
    }

    private fun finish(
        mode: PlacementMode,
        capsule: PxRect,
        hole: PxRect?,
        squareTop: Boolean,
        input: GeometryInput,
        safe: PxRect,
        card: PxRect,
    ): Placement {
        val pad = dp(12, input.densityDpi)
        val (left, right) = if (hole != null) {
            val gap = hole.width / 2 + dp(6, input.densityDpi)
            PxRect(capsule.left + pad, capsule.top, hole.centerX - gap, capsule.bottom) to
                PxRect(hole.centerX + gap, capsule.top, capsule.right - pad, capsule.bottom)
        } else {
            val split = capsule.left + (capsule.width * 0.58).roundToInt()
            val mirrorSplit = capsule.right - (capsule.width * 0.58).roundToInt()
            if (input.isRtl) {
                PxRect(capsule.left + pad, capsule.top, mirrorSplit, capsule.bottom) to
                    PxRect(mirrorSplit, capsule.top, capsule.right - pad, capsule.bottom)
            } else {
                PxRect(capsule.left + pad, capsule.top, split, capsule.bottom) to
                    PxRect(split, capsule.top, capsule.right - pad, capsule.bottom)
            }
        }
        // Right-to-left mirrors the whole row: who on the right, wave and timer on the left.
        val lead = if (input.isRtl) right else left
        val trail = if (input.isRtl) left else right
        return Placement(mode, capsule, lead, trail, squareTop, card, safe, hole)
    }

    /**
     * Keeps a dragged capsule on screen and below the status bar. Returns the
     * new top-left corner.
     */
    fun clampDragged(x: Int, y: Int, width: Int, height: Int, p: Placement, screenH: Int): Pair<Int, Int> {
        val nx = x.coerceIn(p.safe.left, max(p.safe.left, p.safe.right - width))
        val ny = y.coerceIn(0, max(0, screenH - height))
        return nx to ny
    }

    /** A drag stored as a share of the screen, so it survives rotation. */
    fun toRatio(x: Int, y: Int, width: Int, screenW: Int, screenH: Int): Pair<Float, Float> {
        if (screenW <= 0 || screenH <= 0) return 0.5f to 0f
        return ((x + width / 2f) / screenW).coerceIn(0f, 1f) to (y.toFloat() / screenH).coerceIn(0f, 1f)
    }

    fun fromRatio(rx: Float, ry: Float, width: Int, height: Int, p: Placement, screenW: Int, screenH: Int): Pair<Int, Int> {
        val x = (rx * screenW - width / 2f).roundToInt()
        val y = (ry * screenH).roundToInt()
        return clampDragged(x, y, width, height, p, screenH)
    }

    /**
     * Card top and height limit with the keyboard up: shrink first, and move up
     * only when the card would be shorter than [minHeight].
     */
    fun fitAboveIme(cardTop: Int, wanted: Int, imeTop: Int, gap: Int, minHeight: Int, minTop: Int): Pair<Int, Int> {
        if (imeTop <= 0) return cardTop to wanted
        val room = imeTop - gap - cardTop
        if (room >= wanted) return cardTop to wanted
        if (room >= minHeight) return cardTop to room
        val top = max(minTop, imeTop - gap - minHeight)
        return top to max(0, min(wanted, imeTop - gap - top))
    }
}
