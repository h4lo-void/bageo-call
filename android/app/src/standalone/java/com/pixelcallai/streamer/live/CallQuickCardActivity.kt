// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.ValueAnimator
import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import com.pixelcallai.streamer.AppLook
import com.pixelcallai.streamer.R
import kotlin.math.min

/**
 * Layer 2 of the live call experience: a translucent, top-anchored Material 3
 * floating card opened when the owner taps the Android 16 status-bar Live Update
 * chip (or the ongoing call notification). Works without overlay permission and
 * for every notification style.
 *
 * Shows caller, status + live timer, latest conversation lines with translation,
 * verdict chip, "Tell AI" direct input, Hang up and Take over. Tapping the
 * header, transcript, or expand button opens Layer 3 ([CallPreviewActivity]).
 * Tapping outside, collapse, or Back dismisses back to the previous app.
 */
class CallQuickCardActivity : Activity() {
    private lateinit var backdrop: FrameLayout
    private lateinit var card: FloatCardView
    private val main = Handler(Looper.getMainLooper())
    private var started = false
    private var shownCall: String? = null

    private val listener: (LiveState?) -> Unit = { render(it) }

    private val ticker = object : Runnable {
        override fun run() {
            if (!started) return
            card.tick()
            main.postDelayed(this, 1_000L)
        }
    }

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(AppLook.wrap(newBase))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // On a locked phone, delegate to CallPreviewActivity which handles lock-screen privacy.
        if (getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true) {
            startActivity(LiveIntents.previewIntent(this))
            finish()
            return
        }
        val current = LiveCallHub.state()
        if (current == null || current.phase == LivePhase.ENDED || current.phase == LivePhase.OWNER_TOOK_OVER) {
            finish()
            return
        }
        if (current.phase == LivePhase.RINGING) {
            startActivity(LiveIntents.previewIntent(this))
            finish()
            return
        }

        backdrop = FrameLayout(this).apply {
            setOnClickListener { finish() }
        }
        card = FloatCardView(this, cardActions).apply {
            setBackgroundResource(R.drawable.ov_bg_card)
            elevation = dp(10).toFloat()
            clipToOutline = true
            isClickable = true
            isFocusable = true
        }
        val maxWidth = min(resources.displayMetrics.widthPixels - dp(24), dp(420))
        val lp = FrameLayout.LayoutParams(maxWidth, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL)
        backdrop.addView(card, lp)
        setContentView(backdrop)
        applyInsets()
        animateEnter()
    }

    override fun onStart() {
        super.onStart()
        started = true
        LiveCallHub.addListener(listener)
        render(LiveCallHub.state())
        main.postDelayed(ticker, 1_000L)
    }

    override fun onStop() {
        started = false
        main.removeCallbacks(ticker)
        card.stopWave()
        LiveCallHub.removeListener(listener)
        super.onStop()
    }

    private fun applyInsets() {
        val marginH = dp(12)
        val marginTop = dp(8)
        val marginBottom = dp(16)
        updateFeedMaxHeight(0, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
            backdrop.setOnApplyWindowInsetsListener { v, insets ->
                val bars = insets.getInsets(
                    WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime(),
                )
                v.setPadding(
                    marginH + bars.left,
                    marginTop + bars.top,
                    marginH + bars.right,
                    marginBottom + bars.bottom,
                )
                updateFeedMaxHeight(bars.top, bars.bottom)
                insets
            }
        } else {
            val barId = resources.getIdentifier("status_bar_height", "dimen", "android")
            val bar = if (barId != 0) resources.getDimensionPixelSize(barId) else dp(24)
            backdrop.setPadding(marginH, marginTop + bar, marginH, marginBottom)
            updateFeedMaxHeight(bar, 0)
        }
    }

    private fun updateFeedMaxHeight(topInset: Int, bottomInset: Int) {
        val screenH = resources.displayMetrics.heightPixels
        val avail = (screenH - topInset - bottomInset - dp(240)).coerceAtLeast(dp(96))
        val target = min(dp(196), avail)
        card.setSheetFeedHeight(target)
    }

    private fun animateEnter() {
        if (!ValueAnimator.areAnimatorsEnabled()) return
        card.alpha = 0f
        card.translationY = -dp(16).toFloat()
        card.scaleX = 0.96f
        card.scaleY = 0.96f
        card.animate()
            .alpha(1f)
            .translationY(0f)
            .scaleX(1f)
            .scaleY(1f)
            .setDuration(220L)
            .setInterpolator(DecelerateInterpolator())
            .start()
    }

    private fun render(s: LiveState?) {
        if (isFinishing || isDestroyed) return
        if (s == null || s.phase == LivePhase.ENDED || s.phase == LivePhase.OWNER_TOOK_OVER) {
            finish()
            return
        }
        if (s.phase == LivePhase.RINGING) {
            startActivity(LiveIntents.previewIntent(this))
            finish()
            return
        }
        if (shownCall != s.call) {
            shownCall = s.call
            card.clearLines()
        }
        card.bind(s, { key -> label(key) }, CapsuleTint.of(s.verdict), animate = true)
    }

    private fun label(key: String): String {
        val resName = when (key) {
            "note_send_failed" -> "ov_note_failed"
            "note_dropped_stall", "note_dropped_other" -> "ov_note_dropped"
            else -> "ov_$key"
        }
        val ovId = resources.getIdentifier(resName, "string", packageName)
        if (ovId != 0) return getString(ovId)
        val lpId = resources.getIdentifier("lp_$key", "string", packageName)
        if (lpId != 0) return getString(lpId)
        LiveCallHub.state()?.labels?.get(key)?.takeIf { it.isNotBlank() }?.let { return it }
        return LiveCallHub.label(this, key)
    }

    private val cardActions = object : FloatCardView.Actions {
        override fun collapse() {
            finish()
        }

        override fun openFullScreen() {
            startActivity(LiveIntents.previewIntent(this@CallQuickCardActivity))
            finish()
        }

        override fun hangUp() {
            LiveCallHub.act(this@CallQuickCardActivity, LiveAction.Hangup)
            finish()
        }

        override fun takeOver() {
            LiveCallHub.act(this@CallQuickCardActivity, LiveAction.TakeOver)
            finish()
        }

        override fun sendNote(text: String): Boolean =
            LiveCallHub.act(this@CallQuickCardActivity, LiveAction.SendNote(text))

        override fun setTranslate(on: Boolean) {
            LiveCallHub.act(this@CallQuickCardActivity, LiveAction.SetTranslate(on))
        }

        override fun wantFocus() {
            // Activity window already accepts IME input natively.
        }

        override fun labelClosed() {
            render(LiveCallHub.state())
        }
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
}
