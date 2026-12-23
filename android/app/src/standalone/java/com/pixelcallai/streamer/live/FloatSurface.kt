// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ArgbEvaluator
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.app.Application
import android.app.KeyguardManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentCallbacks
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.telecom.TelecomManager
import android.util.Log
import android.view.Display
import android.view.Gravity
import android.view.KeyEvent
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.RoundedCorner
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowInsets
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.view.animation.DecelerateInterpolator
import android.view.animation.OvershootInterpolator
import android.widget.FrameLayout
import android.widget.TextView
import androidx.core.content.ContextCompat
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.R
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Bageo's own floating capsule and card (route 4 in the batch 4 plan): a
 * system overlay at the top of the screen while the AI is on a call. It never
 * takes keyboard focus unless the owner taps the "tell AI" box, so the app
 * underneath keeps typing. Hidden on the lock screen and while a Bageo screen
 * is open; cleared when the call ends, even if the end event never arrives.
 *
 * Start it once per process with [install]. Everything runs on the main thread.
 */
@SuppressLint("StaticFieldLeak")
object FloatSurface : LiveSurface {
    override val kind: SurfaceKind = SurfaceKind.FLOAT

    private const val TAG = "LiveOverlay"
    private const val PREFS = "bageo_notify"
    private const val KEY_X = "n.float.x"
    private const val KEY_Y = "n.float.y"
    private const val MORPH_MS = 400L
    private const val FADE_MS = 250L
    private const val NO_CALL_GRACE_MS = 3_000L
    private const val EVENT_WAIT_MS = 700L

    private val main = Handler(Looper.getMainLooper())
    private var app: Context? = null
    private var wctx: Context? = null
    private var wctxLang: String = ""
    private var wctxTheme: String = ""
    private var wm: WindowManager? = null

    private var root: Root? = null
    private var params: WindowManager.LayoutParams? = null
    private var shell: ShellView? = null
    private var capsule: FloatCapsuleView? = null
    private var card: FloatCardView? = null

    private var placement: Placement? = null
    private var screenW = 0
    private var screenH = 0
    private var capsuleRect: PxRect? = null
    private var cardRect: PxRect? = null
    private var state: LiveState? = null
    private var cardOpen = false
    private var focused = false
    private var morph: ValueAnimator? = null
    private var tintAnim: ValueAnimator? = null
    private var resumed = 0
    private var noCallSince = 0L
    private var imeTop = 0
    private var lastLogged = ""

    private var event: EventCard? = null

    private val listener: (LiveState?) -> Unit = { s -> app?.let { render(it, s) } }

    private val ticker = object : Runnable {
        override fun run() {
            tick()
            if (root != null) main.postDelayed(this, 1_000)
        }
    }

    fun install(ctx: Context) {
        if (!BuildConfig.STANDALONE) return
        val a = ctx.applicationContext ?: ctx
        main.post {
            if (app != null) return@post
            app = a
            LiveSurfaces.register(this)
            LiveCallHub.addListener(listener)
            LiveUpdateEnhancers.onPromotedChanged = { main.post { update(LiveCallHub.state()) } }
            FloatEvents.sink = { c, e -> postEvent(c, e) }
            FloatEvents.dismissSink = { key -> main.post { if (event?.key == key) hideEvent() } }
            watchScreen(a)
            watchActivities(a)
            watchDisplay(a)
            render(a, LiveCallHub.state())
        }
    }

    override fun render(ctx: Context, s: LiveState?) {
        if (!BuildConfig.STANDALONE) return
        if (Looper.myLooper() != Looper.getMainLooper()) {
            main.post { render(ctx, s) }
            return
        }
        if (app == null) app = ctx.applicationContext ?: ctx
        update(s)
    }

    // ---- decisions -------------------------------------------------------

    private fun update(s: LiveState?) {
        val ctx = app ?: return
        if (s == null || s.call != state?.call) {
            cardOpen = false
            card?.clearLines()
        }
        state = s
        if (s == null || s.phase == LivePhase.ENDED || s.phase == LivePhase.OWNER_TOOK_OVER) {
            cardOpen = false
            hide()
            closeEventIfCallBound()
            return
        }
        val ai = NotifyPolicy.settings(ctx).events[NotifyEvent.AI_LIVE]
        val show = FloatRules.decide(
            FloatRules.Inputs(
                phase = s.phase,
                aiLiveOn = ai?.on == true && NotifyPolicy.allOn(ctx),
                style = ai?.style.orEmpty(),
                canDraw = Settings.canDrawOverlays(ctx),
                locked = locked(ctx),
                bageoOnScreen = resumed > 0,
                promoted = LiveUpdateEnhancers.lastPromoted,
                cardOpen = cardOpen,
                sdk = Build.VERSION.SDK_INT,
            ),
        )
        if (root != null && (wctxLang != com.pixelcallai.streamer.Prefs.appLanguage(ctx) ||
                wctxTheme != com.pixelcallai.streamer.Prefs.appThemeMode(ctx))
        ) {
            hide()
            wctx = null
        }
        when (show) {
            FloatRules.Show.NONE -> hide()
            FloatRules.Show.CAPSULE -> showCapsule(s)
            FloatRules.Show.CARD -> showCard(s)
        }
    }

    // ---- window ----------------------------------------------------------

    private fun windowContext(ctx: Context): Context {
        val lang = com.pixelcallai.streamer.Prefs.appLanguage(ctx)
        val theme = com.pixelcallai.streamer.Prefs.appThemeMode(ctx)
        wctx?.takeIf { wctxLang == lang && wctxTheme == theme }?.let { return it }
        val base = com.pixelcallai.streamer.AppLook.wrap(ctx)
        val c = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val dm = base.getSystemService(DisplayManager::class.java)
            val display = dm?.getDisplay(Display.DEFAULT_DISPLAY)
            if (display != null) {
                base.createDisplayContext(display)
                    .createWindowContext(WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, null)
            } else {
                base
            }
        } else {
            base
        }
        wctx = c
        wctxLang = lang
        wctxTheme = theme
        wm = c.getSystemService(WindowManager::class.java)
        c.registerComponentCallbacks(object : ComponentCallbacks {
            override fun onConfigurationChanged(newConfig: Configuration) {
                main.post { relayout(animated = true) }
            }

            @Deprecated("Deprecated in Java")
            override fun onLowMemory() {}
        })
        return c
    }

    private fun ensureWindow(): Boolean {
        if (root != null) return true
        val ctx = app ?: return false
        if (!Settings.canDrawOverlays(ctx)) return false
        val w = windowContext(ctx)
        val themed = com.pixelcallai.streamer.AppLook.wrap(w)
        val manager = wm ?: return false
        val r = Root(themed)
        val sh = ShellView(themed)
        val cap = FloatCapsuleView(themed)
        val crd = FloatCardView(themed, cardActions)
        r.addView(sh, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        r.addView(cap, FrameLayout.LayoutParams(0, 0, Gravity.TOP or Gravity.LEFT))
        r.addView(crd, FrameLayout.LayoutParams(0, 0, Gravity.TOP or Gravity.LEFT))
        crd.visibility = View.GONE
        bindCapsuleTouch(cap)
        r.setOnApplyWindowInsetsListener { _, insets -> onInsets(insets) }

        val lp = WindowManager.LayoutParams(
            1,
            1,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
            PixelFormat.TRANSLUCENT,
        )
        lp.gravity = Gravity.TOP or Gravity.LEFT
        lp.layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        } else {
            WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        lp.title = "Bageo call"
        lp.windowAnimations = 0
        computePlacement()
        val rect = capsuleRect ?: return false
        setBounds(lp, rect)
        try {
            manager.addView(r, lp)
        } catch (e: Exception) {
            Log.w(TAG, "overlay not added: ${e.javaClass.simpleName}")
            return false
        }
        root = r
        params = lp
        shell = sh
        capsule = cap
        card = crd
        LiveCallHub.surfaceShown(SurfaceKind.FLOAT, true)
        main.removeCallbacks(ticker)
        main.postDelayed(ticker, 1_000)
        return true
    }

    private fun hide() {
        morph?.cancel()
        morph = null
        val r = root ?: return
        dropFocus()
        capsule?.stop()
        card?.stopWave()
        try {
            wm?.removeViewImmediate(r)
        } catch (_: Exception) {
        }
        root = null
        params = null
        shell = null
        capsule = null
        card = null
        main.removeCallbacks(ticker)
        LiveCallHub.surfaceShown(SurfaceKind.FLOAT, false)
    }

    private fun setBounds(lp: WindowManager.LayoutParams, r: PxRect) {
        lp.x = r.left
        lp.y = r.top
        lp.width = max(1, r.width)
        lp.height = max(1, r.height)
    }

    private fun applyParams() {
        val r = root ?: return
        val lp = params ?: return
        try {
            wm?.updateViewLayout(r, lp)
        } catch (_: Exception) {
        }
    }

    // ---- geometry --------------------------------------------------------

    private fun computePlacement() {
        val ctx = wctx ?: return
        val manager = wm ?: return
        val input = readGeometry(ctx, manager, LiveText.isUiRtl(ctx)) ?: return
        val p = CutoutGeometry.place(input)
        placement = p
        screenW = input.widthPx
        screenH = input.heightPx
        val saved = savedRatio()
        capsuleRect = if (saved != null) {
            val (x, y) = CutoutGeometry.fromRatio(saved.first, saved.second, p.capsule.width, p.capsule.height, p, screenW, screenH)
            p.capsule.offsetTo(x, y)
        } else {
            p.capsule
        }
        cardRect = cardFor(capsuleRect!!, p)
        val line = "placement mode=${p.mode} rect=${p.capsule} card=$cardRect"
        if (line != lastLogged) {
            lastLogged = line
            Log.i(TAG, line)
        }
    }

    /** The card grows from wherever the capsule is, and stays cleanly below the status bar. */
    private fun cardFor(cap: PxRect, p: Placement): PxRect {
        val ctx = wctx ?: return p.card
        val dp = ctx.resources.displayMetrics.density
        val w = p.card.width
        val h = min(p.card.height, (420 * dp).roundToInt())
        val left = (cap.centerX - w / 2).coerceIn(p.safe.left, max(p.safe.left, p.safe.right - w))
        val top = cap.top.coerceIn(p.safe.top, max(p.safe.top, screenH - h - (16 * dp).roundToInt()))
        val (fitTop, fitH) = CutoutGeometry.fitAboveIme(top, h, imeTop, (8 * dp).roundToInt(), (200 * dp).roundToInt(), p.safe.top)
        return PxRect(left, fitTop, left + w, fitTop + fitH)
    }

    private fun readGeometry(ctx: Context, manager: WindowManager, rtl: Boolean): GeometryInput? {
        val res = ctx.resources
        val dpi = res.displayMetrics.densityDpi
        val sw = res.configuration.smallestScreenWidthDp
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val m = manager.currentWindowMetrics
            val b = m.bounds
            val insets = m.windowInsets
            val cut = insets.displayCutout
            val bar = insets.getInsetsIgnoringVisibility(WindowInsets.Type.statusBars()).top
            val radii = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                listOf(
                    RoundedCorner.POSITION_TOP_LEFT,
                    RoundedCorner.POSITION_TOP_RIGHT,
                    RoundedCorner.POSITION_BOTTOM_RIGHT,
                    RoundedCorner.POSITION_BOTTOM_LEFT,
                ).map { insets.getRoundedCorner(it)?.radius ?: 0 }
            } else {
                listOf(0, 0, 0, 0)
            }
            val fall = cut?.waterfallInsets
            GeometryInput(
                widthPx = b.width(),
                heightPx = b.height(),
                rotation = rotationDegrees(ctx),
                densityDpi = dpi,
                smallestWidthDp = sw,
                statusBarPx = bar,
                cutouts = cut?.boundingRects.orEmpty().map { PxRect(it.left, it.top, it.right, it.bottom) },
                waterfallLeft = fall?.left ?: 0,
                waterfallTop = fall?.top ?: 0,
                waterfallRight = fall?.right ?: 0,
                cornerRadii = radii,
                isRtl = rtl,
            )
        } else {
            @Suppress("DEPRECATION")
            val display = manager.defaultDisplay ?: return null
            val size = Point()
            @Suppress("DEPRECATION")
            display.getRealSize(size)
            val barId = res.getIdentifier("status_bar_height", "dimen", "android")
            val bar = if (barId != 0) res.getDimensionPixelSize(barId) else 0
            GeometryInput(
                widthPx = size.x,
                heightPx = size.y,
                rotation = display.rotation * 90,
                densityDpi = dpi,
                smallestWidthDp = sw,
                statusBarPx = bar,
                cutouts = display.cutout?.boundingRects.orEmpty().map { PxRect(it.left, it.top, it.right, it.bottom) },
                isRtl = rtl,
            )
        }
    }

    private fun rotationDegrees(ctx: Context): Int = try {
        val r = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) ctx.display?.rotation ?: 0 else 0
        r * 90
    } catch (_: Exception) {
        0
    }

    private fun relayout(animated: Boolean) {
        if (root == null) return
        val before = if (cardOpen) cardRect else capsuleRect
        computePlacement()
        val after = (if (cardOpen) cardRect else capsuleRect) ?: return
        layoutChildren()
        if (animated && before != null && before != after && ValueAnimator.areAnimatorsEnabled()) {
            moveWindow(before, after)
        } else {
            params?.let { setBounds(it, after) }
            applyParams()
            drawShell(after, after)
        }
    }

    private fun moveWindow(from: PxRect, to: PxRect) {
        morph?.cancel()
        morph = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = MORPH_MS
            interpolator = DecelerateInterpolator()
            addUpdateListener {
                val t = it.animatedValue as Float
                val r = lerp(from, to, t)
                params?.let { lp -> setBounds(lp, r) }
                applyParams()
                drawShell(r, r)
            }
            start()
        }
    }

    // ---- capsule and card -----------------------------------------------

    private fun showCapsule(s: LiveState) {
        val fresh = root == null
        if (!ensureWindow()) return
        if (fresh) computePlacement()
        val cap = capsuleRect ?: return
        if (card?.visibility == View.VISIBLE) {
            if (morph?.isRunning != true) collapseMorph()
        } else if (fresh) {
            layoutChildren()
            params?.let { setBounds(it, cap) }
            applyParams()
            drawShell(cap, cap)
            capsule?.alpha = 1f
            enterAnimation()
        }
        bindCapsule(s)
        tint(s)
    }

    private fun showCard(s: LiveState) {
        val fresh = root == null
        if (!ensureWindow()) return
        if (fresh) {
            computePlacement()
            layoutChildren()
        }
        val c = card ?: return
        c.bind(s, ::label, CapsuleTint.of(s.verdict), animate = true)
        bindCapsule(s)
        tint(s)
        if (c.visibility != View.VISIBLE) expandMorph(fromNothing = fresh)
    }

    private fun bindCapsule(s: LiveState) {
        val cap = capsule ?: return
        val ctx = app ?: wctx ?: return
        val uiRtl = LiveText.isUiRtl(ctx)
        val name = LiveText.callerTitle(com.pixelcallai.streamer.Prefs.localized(ctx), s).ifBlank { label("ring_unknown") }
        val elapsed = if (s.startedAtMs > 0) System.currentTimeMillis() - s.startedAtMs else 0L
        cap.bind(
            androidx.core.text.BidiFormatter.getInstance(uiRtl).unicodeWrap(name),
            s.aiSpeaking,
            elapsed,
            label("capsule_desc"),
            animate = true,
            tint = CapsuleTint.of(s.verdict),
        )
        placement?.let { cap.place(it, uiRtl) }
        card?.takeIf { it.visibility == View.VISIBLE }?.bind(s, ::label, CapsuleTint.of(s.verdict), animate = true)
    }

    private fun layoutChildren() {
        val cap = capsuleRect ?: return
        val crd = cardRect ?: return
        val lp = params
        val ox = lp?.x ?: cap.left
        val oy = lp?.y ?: cap.top
        val uiRtl = (app ?: wctx)?.let { LiveText.isUiRtl(it) } == true
        capsule?.let { v ->
            v.layoutParams = FrameLayout.LayoutParams(cap.width, cap.height, Gravity.TOP or Gravity.LEFT)
            v.translationX = (cap.left - ox).toFloat()
            v.translationY = (cap.top - oy).toFloat()
            placement?.let { v.place(it, uiRtl) }
        }
        card?.let { v ->
            v.layoutParams = FrameLayout.LayoutParams(crd.width, crd.height, Gravity.TOP or Gravity.LEFT)
            v.translationX = (crd.left - ox).toFloat()
            v.translationY = (crd.top - oy).toFloat()
        }
    }

    /** Window origin moved: children are placed relative to it. */
    private fun offsetChildren(originX: Int, originY: Int) {
        capsuleRect?.let { r ->
            capsule?.translationX = (r.left - originX).toFloat()
            capsule?.translationY = (r.top - originY).toFloat()
        }
        cardRect?.let { r ->
            card?.translationX = (r.left - originX).toFloat()
            card?.translationY = (r.top - originY).toFloat()
        }
    }

    private fun drawShell(r: PxRect, window: PxRect) {
        val ctx = wctx ?: return
        val dp = ctx.resources.displayMetrics.density
        val isCard = cardOpen
        val radius = if (isCard) 24 * dp else r.height / 2f
        shell?.set(
            (r.left - window.left).toFloat(),
            (r.top - window.top).toFloat(),
            (r.right - window.left).toFloat(),
            (r.bottom - window.top).toFloat(),
            radius,
        )
    }

    private fun enterAnimation() {
        val r = root ?: return
        if (!ValueAnimator.areAnimatorsEnabled()) return
        r.alpha = 0f
        r.scaleX = 0.92f
        r.scaleY = 0.92f
        r.animate().alpha(1f).scaleX(1f).scaleY(1f).setDuration(FADE_MS).setInterpolator(OvershootInterpolator(1.4f)).start()
    }

    private fun expandMorph(fromNothing: Boolean) {
        val from = capsuleRect ?: return
        val to = cardRect ?: return
        val c = card ?: return
        val cap = capsule ?: return
        cardOpen = true
        val win = union(from, to)
        params?.let { setBounds(it, win) }
        params?.flags = (params?.flags ?: 0) or WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH
        applyParams()
        offsetChildren(win.left, win.top)
        c.visibility = View.VISIBLE
        morph?.cancel()
        if (!ValueAnimator.areAnimatorsEnabled() || fromNothing) {
            cap.visibility = View.GONE
            c.alpha = 1f
            settle(to)
            return
        }
        c.alpha = 0f
        c.scaleX = 0.96f
        c.scaleY = 0.96f
        c.animate().alpha(1f).scaleX(1f).scaleY(1f).setStartDelay(120).setDuration(FADE_MS).start()
        cap.animate().alpha(0f).setDuration(120).start()
        morph = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = MORPH_MS
            interpolator = OvershootInterpolator(0.9f)
            addUpdateListener { drawShell(lerp(from, to, it.animatedValue as Float), win) }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (morph !== animation) return
                    cap.visibility = View.GONE
                    settle(to)
                }
            })
            start()
        }
    }

    private fun collapseMorph() {
        val from = cardRect ?: return
        val to = capsuleRect ?: return
        val c = card ?: return
        val cap = capsule ?: return
        dropFocus()
        cardOpen = false
        val promoted = LiveUpdateEnhancers.lastPromoted
        val win = union(from, to)
        params?.let { setBounds(it, win) }
        params?.flags = (params?.flags ?: 0) and WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH.inv()
        applyParams()
        offsetChildren(win.left, win.top)
        cap.visibility = View.VISIBLE
        morph?.cancel()
        if (!ValueAnimator.areAnimatorsEnabled()) {
            c.visibility = View.GONE
            cap.alpha = 1f
            if (promoted) hide() else settle(to)
            return
        }
        c.animate().alpha(0f).setStartDelay(0).setDuration(150).start()
        cap.alpha = 0f
        cap.animate().alpha(1f).setStartDelay(200).setDuration(FADE_MS).start()
        morph = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = MORPH_MS
            interpolator = OvershootInterpolator(0.9f)
            addUpdateListener { drawShell(lerp(from, to, it.animatedValue as Float), win) }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (morph !== animation) return
                    c.visibility = View.GONE
                    // With the system chip on screen, the capsule was only the way into the card.
                    if (promoted) hide() else settle(to)
                }
            })
            start()
        }
    }

    private fun settle(r: PxRect) {
        params?.let { setBounds(it, r) }
        applyParams()
        offsetChildren(r.left, r.top)
        drawShell(r, r)
    }

    private fun tint(s: LiveState) {
        val sh = shell ?: return
        val tint = CapsuleTint.of(s.verdict)
        val target = if (cardOpen || tint == CapsuleTint.NORMAL) {
            sh.context.getColor(R.color.bg_surface)
        } else if (tint == CapsuleTint.SCAM) {
            sh.context.getColor(R.color.bg_bad)
        } else {
            sh.context.getColor(R.color.bg_warn_soft)
        }
        sh.setBorderColor(sh.context.getColor(R.color.bg_line))
        if (sh.color() == target || tintAnim?.isRunning == true) return
        if (!ValueAnimator.areAnimatorsEnabled()) {
            sh.setColor(target)
            return
        }
        tintAnim = ValueAnimator.ofObject(ArgbEvaluator(), sh.color(), target).apply {
            duration = FADE_MS
            addUpdateListener { sh.setColor(it.animatedValue as Int) }
            start()
        }
    }

    private fun union(a: PxRect, b: PxRect): PxRect =
        PxRect(min(a.left, b.left), min(a.top, b.top), max(a.right, b.right), max(a.bottom, b.bottom))

    private fun lerp(a: PxRect, b: PxRect, t: Float): PxRect = PxRect(
        (a.left + (b.left - a.left) * t).roundToInt(),
        (a.top + (b.top - a.top) * t).roundToInt(),
        (a.right + (b.right - a.right) * t).roundToInt(),
        (a.bottom + (b.bottom - a.bottom) * t).roundToInt(),
    )

    // ---- touch, focus, keyboard ------------------------------------------

    @SuppressLint("ClickableViewAccessibility")
    private fun bindCapsuleTouch(v: View) {
        val slop = ViewConfiguration.get(v.context).scaledTouchSlop
        var downX = 0f
        var downY = 0f
        var startX = 0
        var startY = 0
        var dragging = false
        v.setOnTouchListener { view, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = ev.rawX
                    downY = ev.rawY
                    startX = params?.x ?: 0
                    startY = params?.y ?: 0
                    dragging = false
                    view.animate().scaleX(0.96f).scaleY(0.96f).setDuration(90).start()
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = ev.rawX - downX
                    val dy = ev.rawY - downY
                    if (!dragging && (abs(dx) > slop || abs(dy) > slop)) dragging = true
                    if (dragging) dragTo(startX + dx.roundToInt(), startY + dy.roundToInt())
                }
                MotionEvent.ACTION_UP -> {
                    view.animate().scaleX(1f).scaleY(1f).setDuration(180).start()
                    if (dragging) {
                        saveRatio()
                    } else {
                        view.performClick()
                        cardOpen = true
                        state?.let { showCard(it) }
                    }
                }
                MotionEvent.ACTION_CANCEL -> view.animate().scaleX(1f).scaleY(1f).setDuration(180).start()
            }
            true
        }
    }

    private fun dragTo(x: Int, y: Int) {
        val p = placement ?: return
        val cap = capsuleRect ?: return
        val (nx, ny) = CutoutGeometry.clampDragged(x, y, cap.width, cap.height, p, screenH)
        capsuleRect = cap.offsetTo(nx, ny)
        cardRect = cardFor(capsuleRect!!, p)
        params?.let { setBounds(it, capsuleRect!!) }
        applyParams()
        offsetChildren(nx, ny)
        drawShell(capsuleRect!!, capsuleRect!!)
    }

    private fun saveRatio() {
        val cap = capsuleRect ?: return
        val (rx, ry) = CutoutGeometry.toRatio(cap.left, cap.top, cap.width, screenW, screenH)
        prefs()?.edit()?.putString(KEY_X, rx.toString())?.putString(KEY_Y, ry.toString())?.apply()
    }

    private fun savedRatio(): Pair<Float, Float>? {
        val p = prefs() ?: return null
        fun read(k: String): Float? = try {
            p.getString(k, null)?.toFloatOrNull()
        } catch (_: ClassCastException) {
            try {
                p.getFloat(k, -1f).takeIf { it >= 0f }
            } catch (_: Exception) {
                null
            }
        }
        val x = read(KEY_X) ?: return null
        val y = read(KEY_Y) ?: return null
        return x to y
    }

    private fun prefs() = try {
        app?.createDeviceProtectedStorageContext()?.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    } catch (_: Exception) {
        null
    }

    private fun takeFocus() {
        val lp = params ?: return
        if (focused) return
        focused = true
        lp.flags = lp.flags and WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE.inv()
        @Suppress("DEPRECATION")
        lp.softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_PAN or
            WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE
        applyParams()
        val input = card?.input ?: return
        input.post {
            input.requestFocus()
            input.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(input, 0)
        }
    }

    private fun dropFocus() {
        val lp = params ?: return
        if (!focused) return
        focused = false
        card?.input?.let { v ->
            v.context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(v.windowToken, 0)
            v.clearFocus()
        }
        lp.flags = lp.flags or WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
        imeTop = 0
        applyParams()
    }

    private fun onInsets(insets: WindowInsets): WindowInsets {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return insets
        val ime = insets.getInsets(WindowInsets.Type.ime()).bottom
        val newTop = if (ime > 0 && screenH > 0) screenH - ime else 0
        if (newTop != imeTop) {
            imeTop = newTop
            main.post {
                if (!cardOpen || morph?.isRunning == true) return@post
                val p = placement ?: return@post
                val cap = capsuleRect ?: return@post
                cardRect = cardFor(cap, p)
                layoutChildren()
                cardRect?.let { settle(it) }
            }
        }
        return insets
    }

    private val cardActions = object : FloatCardView.Actions {
        override fun collapse() {
            state?.let {
                cardOpen = false
                if (capsule != null) collapseMorph()
            }
        }

        override fun openFullScreen() {
            val ctx = app ?: return
            cardOpen = false
            hide()
            try {
                ctx.startActivity(LiveIntents.previewIntent(ctx))
            } catch (e: Exception) {
                Log.w(TAG, "full screen open failed: ${e.javaClass.simpleName}")
            }
        }

        override fun hangUp() {
            app?.let { LiveCallHub.act(it, LiveAction.Hangup) }
        }

        override fun takeOver() {
            val ctx = app ?: return
            cardOpen = false
            hide()
            LiveCallHub.act(ctx, LiveAction.TakeOver)
        }

        override fun sendNote(text: String): Boolean {
            val ctx = app ?: return false
            return LiveCallHub.act(ctx, LiveAction.SendNote(text))
        }

        override fun setTranslate(on: Boolean) {
            app?.let { LiveCallHub.act(it, LiveAction.SetTranslate(on)) }
        }

        override fun wantFocus() {
            takeFocus()
        }

        override fun labelClosed() {
            app?.let { render(it, LiveCallHub.state()) }
        }
    }

    /** Catches the back key and touches outside the card, which fold it back. */
    private class Root(ctx: Context) : FrameLayout(ctx) {
        override fun dispatchKeyEvent(event: KeyEvent): Boolean {
            if (event.keyCode == KeyEvent.KEYCODE_BACK && cardOpen) {
                if (event.action == KeyEvent.ACTION_UP) cardActions.collapse()
                return true
            }
            return super.dispatchKeyEvent(event)
        }

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_OUTSIDE && cardOpen) {
                cardActions.collapse()
                return true
            }
            return super.onTouchEvent(event)
        }
    }

    // ---- safety nets -----------------------------------------------------

    private fun tick() {
        val s = state
        val hub = LiveCallHub.state()
        if (hub == null || hub.phase == LivePhase.ENDED || (s != null && hub.call != s.call)) {
            update(hub)
            return
        }
        if (!telecomInCall()) {
            if (noCallSince == 0L) noCallSince = SystemClock.elapsedRealtime()
            if (SystemClock.elapsedRealtime() - noCallSince > NO_CALL_GRACE_MS) {
                // The end event can be lost (socket gone, Bageo restarted): no call on the phone, no window.
                cardOpen = false
                hide()
                closeEventIfCallBound()
                return
            }
        } else {
            noCallSince = 0L
        }
        if (s != null && s.startedAtMs > 0) {
            capsule?.tick(System.currentTimeMillis() - s.startedAtMs)
            card?.takeIf { it.visibility == View.VISIBLE }?.tick()
        }
        app?.let { LiveUpdateEnhancers.refreshPromoted(it) }
        val promoted = LiveUpdateEnhancers.lastPromoted
        if (promoted && !cardOpen && root != null) update(s)
    }

    private fun telecomInCall(): Boolean {
        val ctx = app ?: return true
        // Replayed test calls (LiveReplayReceiver) have no phone call behind them.
        if (BuildConfig.DEBUG || replayFlagOn()) return true
        return try {
            ctx.getSystemService(TelecomManager::class.java)?.isInCall ?: true
        } catch (_: SecurityException) {
            true
        }
    }

    private fun replayFlagOn(): Boolean = try {
        java.io.File("/data/local/tmp/bageo_live_replay_on").exists()
    } catch (_: Exception) {
        false
    }

    private fun locked(ctx: Context): Boolean =
        ctx.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true

    private fun watchScreen(ctx: Context) {
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        ContextCompat.registerReceiver(
            ctx,
            object : BroadcastReceiver() {
                override fun onReceive(c: Context, intent: Intent) {
                    when (intent.action) {
                        Intent.ACTION_SCREEN_OFF -> {
                            cardOpen = false
                            hide()
                            hideEvent()
                        }
                        Intent.ACTION_USER_PRESENT -> update(LiveCallHub.state())
                    }
                }
            },
            filter,
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    private fun watchActivities(ctx: Context) {
        val a = ctx as? Application ?: return
        a.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityResumed(activity: Activity) {
                resumed++
                update(state)
            }

            override fun onActivityPaused(activity: Activity) {
                resumed = max(0, resumed - 1)
                main.postDelayed({ update(state) }, 150)
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityStarted(activity: Activity) {}
            override fun onActivityStopped(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })
    }

    private fun watchDisplay(ctx: Context) {
        val dm = ctx.getSystemService(DisplayManager::class.java) ?: return
        dm.registerDisplayListener(object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) {}
            override fun onDisplayRemoved(displayId: Int) {}
            override fun onDisplayChanged(displayId: Int) {
                // Rotation, folding, and the emulated cutouts in developer options all land here.
                if (displayId == Display.DEFAULT_DISPLAY) relayout(animated = true)
            }
        }, main)
    }

    // ---- labels ----------------------------------------------------------

    /** Follows the app's UI language first (all 72 languages are bundled), then falls back to call labels. */
    private fun label(key: String): String {
        val res = when (key) {
            "note_send_failed" -> "ov_note_failed"
            "note_dropped_stall", "note_dropped_other" -> "ov_note_dropped"
            else -> "ov_$key"
        }
        val base = app ?: wctx
        if (base != null) {
            val lc = com.pixelcallai.streamer.Prefs.localized(base)
            val ovId = lc.resources.getIdentifier(res, "string", base.packageName)
            if (ovId != 0) return lc.getString(ovId)
            val lpId = lc.resources.getIdentifier("lp_$key", "string", base.packageName)
            if (lpId != 0) return lc.getString(lpId)
        }
        val s = state
        s?.labels?.get(key)?.takeIf { it.isNotBlank() }?.let { return it }
        s?.labels?.get("n_live_$key")?.takeIf { it.isNotBlank() }?.let { return it }
        return ""
    }

    // ---- small cards for the other events ---------------------------------

    private class EventCard(
        val view: View,
        val params: WindowManager.LayoutParams,
        val call: String?,
        val sticky: Boolean,
        val key: String? = null,
    )

    private fun postEvent(ctx: Context, e: FloatEventCard): Boolean {
        if (Looper.myLooper() != Looper.getMainLooper()) return postEventFromWorker(ctx, e)
        if (app == null) app = ctx.applicationContext ?: ctx
        val a = app ?: return false
        // Over Bageo itself only for the settings page's preview; real events then go to the banner.
        if (!Settings.canDrawOverlays(a) || locked(a) || (resumed > 0 && !e.allowOverBageo)) return false
        hideEvent()
        val w = windowContext(a)
        val manager = wm ?: return false
        if (placement == null) {
            readGeometry(w, manager, LiveText.isUiRtl(a))?.let {
                placement = CutoutGeometry.place(it)
                screenW = it.widthPx
                screenH = it.heightPx
            }
        }
        val p = placement ?: return false
        val themed = com.pixelcallai.streamer.AppLook.wrap(w)
        val v = LayoutInflater.from(themed).inflate(R.layout.ov_event_card, null)
        v.layoutDirection = if (LiveText.isUiRtl(a)) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        v.findViewById<TextView>(R.id.ov_ev_title).text = e.title
        v.findViewById<TextView>(R.id.ov_ev_text).text = e.text
        v.findViewById<View>(R.id.ov_ev_close).setOnClickListener { hideEvent() }
        val buttons = listOf(v.findViewById<TextView>(R.id.ov_ev_btn1), v.findViewById<TextView>(R.id.ov_ev_btn2))
        e.actions.take(2).forEachIndexed { i, (title, pi) ->
            buttons[i].text = title
            buttons[i].visibility = View.VISIBLE
            buttons[i].setOnClickListener {
                send(pi)
                hideEvent()
            }
        }
        if (e.actions.size < 2) buttons[1].visibility = View.GONE
        if (e.actions.isNotEmpty()) v.findViewById<View>(R.id.ov_ev_buttons).visibility = View.VISIBLE
        e.open?.let { pi ->
            v.setOnClickListener {
                send(pi)
                hideEvent()
            }
        }
        val dp = w.resources.displayMetrics.density
        val width = p.card.width
        val below = capsuleRect?.takeIf { root != null }?.bottom
        val top = if (below != null) below + (8 * dp).roundToInt() else p.safe.top
        val left = (p.capsule.centerX - width / 2).coerceIn(p.safe.left, max(p.safe.left, p.safe.right - width))
        val lp = WindowManager.LayoutParams(
            width,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
            PixelFormat.TRANSLUCENT,
        )
        lp.gravity = Gravity.TOP or Gravity.LEFT
        lp.x = left
        lp.y = top
        lp.title = "Bageo notice"
        try {
            manager.addView(v, lp)
        } catch (ex: Exception) {
            Log.w(TAG, "event card not added: ${ex.javaClass.simpleName}")
            return false
        }
        val dismissMs = FloatEvents.dismissAfterMs(e)
        val sticky = dismissMs == null
        val call = LiveCallHub.state()?.takeIf { it.phase != LivePhase.ENDED }?.call
        event = EventCard(v, lp, call, sticky, e.key)
        if (ValueAnimator.areAnimatorsEnabled()) {
            v.alpha = 0f
            v.translationY = -12 * dp
            v.animate().alpha(1f).translationY(0f).setDuration(FADE_MS).setInterpolator(DecelerateInterpolator()).start()
        }
        dismissMs?.let { ms ->
            val shown = v
            main.postDelayed({ if (event?.view === shown) hideEvent() }, ms)
        }
        return true
    }

    /**
     * Off the main thread the answer is what addView on the main thread did, so a card that
     * was not drawn still gets its banner. A main thread too busy to start in time drops the
     * card (never drawn late) and the caller shows the banner.
     */
    private fun postEventFromWorker(ctx: Context, e: FloatEventCard): Boolean {
        // 0 waiting, 1 running on the main thread, 2 the caller stopped waiting.
        val stage = AtomicInteger(0)
        val shown = AtomicBoolean(false)
        val done = CountDownLatch(1)
        val queued = main.post {
            if (stage.compareAndSet(0, 1)) {
                try {
                    shown.set(postEvent(ctx, e))
                } catch (ex: Exception) {
                    Log.w(TAG, "event card failed: ${ex.javaClass.simpleName}")
                } finally {
                    done.countDown()
                }
            }
        }
        if (!queued) return false
        var interrupted = false
        try {
            if (done.await(EVENT_WAIT_MS, TimeUnit.MILLISECONDS)) return shown.get()
        } catch (_: InterruptedException) {
            interrupted = true
        }
        try {
            if (stage.compareAndSet(0, 2)) return false
            // Already running on the main thread, which never waits for this one.
            while (done.count > 0) {
                try {
                    done.await()
                } catch (_: InterruptedException) {
                    interrupted = true
                }
            }
            return shown.get()
        } finally {
            if (interrupted) Thread.currentThread().interrupt()
        }
    }

    private fun send(pi: PendingIntent) {
        try {
            pi.send()
        } catch (_: Exception) {
        }
    }

    private fun hideEvent() {
        val e = event ?: return
        event = null
        try {
            wm?.removeViewImmediate(e.view)
        } catch (_: Exception) {
        }
    }

    /** Cards that wait for the owner stay until handled, or until the call they came with ends. */
    private fun closeEventIfCallBound() {
        val e = event ?: return
        if (e.call != null) hideEvent()
    }
}
