// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.animation.LinearInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import com.pixelcallai.streamer.R
import kotlin.math.max
import kotlin.math.sin

/**
 * Fallback collapsed capsule (Android < 16 or when Live Updates promotion is off):
 * who is calling, a wave while the AI talks, and the call time, placed cleanly
 * below the status bar by [CutoutGeometry].
 */
class FloatCapsuleView(ctx: Context) : FrameLayout(ctx) {
    private val dp = resources.displayMetrics.density
    private val dotBg = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(ctx.getColor(R.color.bg_accent))
    }
    private val dot = View(ctx).apply { background = dotBg }
    private val who = TextView(ctx).apply {
        setTextColor(ctx.getColor(R.color.bg_text))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
        typeface = android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.NORMAL)
        isSingleLine = true
        ellipsize = TextUtils.TruncateAt.END
        textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        includeFontPadding = false
    }
    private val wave = WaveView(ctx)
    private val timer = TextView(ctx).apply {
        setTextColor(ctx.getColor(R.color.bg_muted))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        isSingleLine = true
        // Same width for every digit so the row never jumps; digits stay left-to-right.
        fontFeatureSettings = "tnum"
        textDirection = View.TEXT_DIRECTION_LTR
        includeFontPadding = false
    }
    private val lead = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL or Gravity.START
    }
    private val trail = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL or Gravity.END
    }

    init {
        val d7 = (7 * dp).toInt()
        lead.addView(dot, LinearLayout.LayoutParams(d7, d7).apply { marginEnd = (7 * dp).toInt() })
        lead.addView(who, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        trail.addView(wave, LinearLayout.LayoutParams((16 * dp).toInt(), (14 * dp).toInt()))
        trail.addView(timer, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = (6 * dp).toInt()
        })
        addView(lead)
        addView(trail)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        isClickable = true
        isFocusable = false
    }

    /** Zones are absolute; they are placed relative to the capsule, so they move with it when dragged. */
    fun place(p: Placement, rtl: Boolean) {
        val dir = if (rtl) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        layoutDirection = dir
        lead.layoutDirection = dir
        trail.layoutDirection = dir
        position(lead, p.lead, p.capsule)
        position(trail, p.trail, p.capsule)
    }

    private fun position(v: View, zone: PxRect, capsule: PxRect) {
        val lp = LayoutParams(max(0, zone.width), capsule.height)
        lp.gravity = Gravity.TOP or Gravity.LEFT
        v.layoutParams = lp
        v.translationX = (zone.left - capsule.left).toFloat()
        v.translationY = 0f
    }

    fun bind(
        name: String,
        speaking: Boolean,
        elapsedMs: Long,
        description: String,
        animate: Boolean,
        tint: CapsuleTint = CapsuleTint.NORMAL,
    ) {
        if (who.text?.toString() != name) who.text = name
        val (fg, sub, accent) = when (tint) {
            CapsuleTint.SCAM -> Triple(
                context.getColor(R.color.bg_on_bad),
                context.getColor(R.color.bg_on_bad),
                context.getColor(R.color.bg_on_bad),
            )
            CapsuleTint.URGENT -> Triple(
                context.getColor(R.color.bg_warn),
                context.getColor(R.color.bg_warn),
                context.getColor(R.color.bg_warn),
            )
            CapsuleTint.NORMAL -> Triple(
                context.getColor(R.color.bg_text),
                context.getColor(R.color.bg_muted),
                context.getColor(R.color.bg_accent),
            )
        }
        who.setTextColor(fg)
        timer.setTextColor(sub)
        dotBg.setColor(accent)
        wave.setColor(accent)
        wave.setSpeaking(speaking, animate)
        timer.text = clock(elapsedMs)
        contentDescription = "$description $name"
    }

    fun tick(elapsedMs: Long) {
        timer.text = clock(elapsedMs)
    }

    fun stop() {
        wave.setSpeaking(false, false)
    }

    companion object {
        fun clock(ms: Long): String {
            val total = max(0L, ms / 1000)
            val h = total / 3600
            val m = (total % 3600) / 60
            val s = total % 60
            return if (h > 0) String.format(java.util.Locale.ROOT, "%d:%02d:%02d", h, m, s)
            else String.format(java.util.Locale.ROOT, "%02d:%02d", m, s)
        }
    }
}

/** Three bars that move while the AI speaks; still bars when it listens or motion is off. */
class WaveView(ctx: Context) : View(ctx) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = ctx.getColor(R.color.bg_accent)
        strokeCap = Paint.Cap.ROUND
        strokeWidth = 2f * resources.displayMetrics.density
    }
    private var phase = 0f
    private var speaking = false
    private var animator: ValueAnimator? = null

    fun setColor(argb: Int) {
        if (paint.color != argb) {
            paint.color = argb
            invalidate()
        }
    }

    fun setSpeaking(on: Boolean, animate: Boolean) {
        if (on == speaking && (animator != null) == (on && animate)) return
        speaking = on
        animator?.cancel()
        animator = null
        if (on && animate && ValueAnimator.areAnimatorsEnabled()) {
            animator = ValueAnimator.ofFloat(0f, (2 * Math.PI).toFloat()).apply {
                duration = 1000
                repeatCount = ValueAnimator.INFINITE
                interpolator = LinearInterpolator()
                addUpdateListener {
                    phase = it.animatedValue as Float
                    invalidate()
                }
                start()
            }
        }
        invalidate()
    }

    override fun onDetachedFromWindow() {
        animator?.cancel()
        animator = null
        super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        val gap = w / 4f
        val cy = h / 2f
        val min = paint.strokeWidth
        for (i in 0 until 3) {
            val x = gap * (i + 1)
            val amp = if (speaking && animator != null) {
                (0.5f + 0.5f * sin(phase - i * 0.9f)) * (h * 0.8f - min) + min
            } else if (speaking) {
                h * 0.55f
            } else {
                min
            }
            canvas.drawLine(x, cy - amp / 2f, x, cy + amp / 2f, paint)
        }
    }
}

/**
 * Draws the Material 3 elevated surface that morphs between capsule and card.
 * Only the drawn rectangle changes, so the window never re-lays out mid-animation.
 */
class ShellView(ctx: Context) : View(ctx) {
    private val dp = resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = ctx.getColor(R.color.bg_surface)
    }
    private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1f * dp
        color = ctx.getColor(R.color.bg_line)
    }
    private val rect = RectF()
    private val strokeRect = RectF()
    private val path = Path()
    private var radius = 0f
    private var squareTop = false

    fun set(left: Float, top: Float, right: Float, bottom: Float, r: Float, square: Boolean) {
        rect.set(left, top, right, bottom)
        radius = r
        squareTop = square
        invalidate()
    }

    fun setColor(argb: Int) {
        if (paint.color != argb) {
            paint.color = argb
            invalidate()
        }
    }

    fun setBorderColor(argb: Int) {
        if (borderPaint.color != argb) {
            borderPaint.color = argb
            invalidate()
        }
    }

    fun color(): Int = paint.color

    override fun onDraw(canvas: Canvas) {
        if (rect.isEmpty) return
        val r = radius.coerceAtMost(rect.height() / 2f).coerceAtMost(rect.width() / 2f)
        val half = borderPaint.strokeWidth / 2f
        strokeRect.set(rect.left + half, rect.top + half, rect.right - half, rect.bottom - half)
        if (!squareTop) {
            canvas.drawRoundRect(rect, r, r, paint)
            canvas.drawRoundRect(strokeRect, r, r, borderPaint)
            return
        }
        path.reset()
        path.addRoundRect(rect, floatArrayOf(0f, 0f, 0f, 0f, r, r, r, r), Path.Direction.CW)
        canvas.drawPath(path, paint)
        canvas.drawPath(path, borderPaint)
    }
}
