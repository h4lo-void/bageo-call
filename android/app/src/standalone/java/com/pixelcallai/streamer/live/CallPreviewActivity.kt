// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.ValueAnimator
import android.app.Activity
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.AttributeSet
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.view.animation.DecelerateInterpolator
import android.widget.Button
import android.widget.EditText
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.content.ContextCompat
import com.pixelcallai.streamer.CallAudioService
import com.pixelcallai.streamer.Prefs
import com.pixelcallai.streamer.R
import com.pixelcallai.streamer.VerdictBanner

/**
 * The ring preview and, once the AI has answered, the live preview of the same call (plan 6.3).
 * Reads only [LiveCallHub.state]; every button is a [LiveCallHub.act]. Names, numbers and the
 * call's words are shown as plain text. Opens on the lock screen; there the last call and the
 * call's words stay hidden unless the owner's lock setting allows them ([LiveCallHub.contentHiddenOnLock]).
 */
class CallPreviewActivity : Activity() {
    private lateinit var root: View
    private lateinit var status: TextView
    private lateinit var dot: View
    private lateinit var translate: TextView
    private lateinit var name: TextView
    private lateinit var sub: TextView
    private lateinit var last: TextView
    private lateinit var verdictRow: View
    private lateinit var verdict: TextView
    private lateinit var verdictClose: Button
    private lateinit var feedScroll: ScrollView
    private lateinit var feed: LinearLayout
    private lateinit var wave: LiveWaveView
    private lateinit var notice: TextView
    private lateinit var ask: View
    private lateinit var input: EditText
    private lateinit var send: ImageButton
    private lateinit var countdown: LiveCountdownView
    private val acts = arrayOfNulls<Act>(3)

    private val handler = Handler(Looper.getMainLooper())
    private val rows = LinkedHashMap<String, Row>()
    private var shownCall: String? = null
    private var shownPhase: LivePhase? = null
    private var started = false
    private var previewState: LiveState? = null
    private var previewDeadlineElapsedMs = 0L

    /** The screen went off and has not come back on: the call's words are hidden at once. */
    private var screenOff = false

    private val previewClose = Runnable {
        if (!isFinishing && !isDestroyed && LiveCallHub.state() == null && previewState != null) {
            finish()
        }
    }

    private val listener: (LiveState?) -> Unit = { render(currentOrPreview(it)) }

    /** Lock and unlock switch what is shown right away, not on the next tick. */
    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            when (intent?.action) {
                Intent.ACTION_SCREEN_OFF -> screenOff = true
                Intent.ACTION_SCREEN_ON, Intent.ACTION_USER_PRESENT -> screenOff = false
                else -> return
            }
            render(currentOrPreview(LiveCallHub.state()))
        }
    }
    private val tick = object : Runnable {
        override fun run() {
            if (!started) return
            if (LiveCallHub.state() == null && previewState != null) {
                if (NotifyPolicy.isPhoneCallBusy(this@CallPreviewActivity) || SystemClock.elapsedRealtime() >= previewDeadlineElapsedMs) {
                    finish()
                    return
                }
            }
            render(currentOrPreview(LiveCallHub.state()))
            handler.postDelayed(this, 1_000L)
        }
    }

    private class Act(val box: View, val icon: ImageView, val label: TextView)

    private class Row(val box: LinearLayout, val who: TextView, val text: TextView, val tr: TextView, val mark: ImageView)

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(com.pixelcallai.streamer.AppLook.wrap(newBase))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        }
        setContentView(R.layout.activity_call_preview)
        root = findViewById(R.id.lpRoot)
        status = findViewById(R.id.lpStatus)
        dot = findViewById(R.id.lpDot)
        translate = findViewById(R.id.lpTranslate)
        name = findViewById(R.id.lpName)
        sub = findViewById(R.id.lpSub)
        last = findViewById(R.id.lpLast)
        verdictRow = findViewById(R.id.lpVerdictRow)
        verdict = findViewById(R.id.lpVerdict)
        verdictClose = findViewById(R.id.lpVerdictClose)
        verdictClose.setOnClickListener {
            val id = LiveCallHub.state()?.recordId ?: return@setOnClickListener
            val snap = VerdictBanner.visible(id) ?: return@setOnClickListener
            CallAudioService.dismissLabel(snap.callId, snap.tag)
            render(LiveCallHub.state())
        }
        feedScroll = findViewById(R.id.lpFeedScroll)
        feed = findViewById(R.id.lpFeed)
        wave = findViewById(R.id.lpWave)
        notice = findViewById(R.id.lpNotice)
        ask = findViewById(R.id.lpAsk)
        input = findViewById(R.id.lpInput)
        send = findViewById(R.id.lpSend)
        countdown = findViewById(R.id.lpCountdown)
        acts[0] = Act(findViewById(R.id.lpAct1), findViewById(R.id.lpAct1Icon), findViewById(R.id.lpAct1Label))
        acts[1] = Act(findViewById(R.id.lpAct2), findViewById(R.id.lpAct2Icon), findViewById(R.id.lpAct2Label))
        acts[2] = Act(findViewById(R.id.lpAct3), findViewById(R.id.lpAct3Icon), findViewById(R.id.lpAct3Label))
        applyInsets()
        for (a in acts) pressFeedback(a!!.box)
        pressFeedback(send)
        pressFeedback(translate)
        send.setOnClickListener { sendNote() }
        input.setOnEditorActionListener { _, id, _ ->
            if (id == EditorInfo.IME_ACTION_SEND) {
                sendNote()
                true
            } else {
                false
            }
        }
        translate.setOnClickListener {
            val s = LiveCallHub.state()
            if (s == null) {
                val p = previewState ?: return@setOnClickListener
                previewState = p.copy(translateDismissed = !p.translateDismissed)
                render(previewState)
                return@setOnClickListener
            }
            LiveCallHub.act(this, LiveAction.SetTranslate(on = s.translateDismissed))
        }
        last.setOnClickListener { unlockIfHidden() }
        if (savedInstanceState != null) {
            previewDeadlineElapsedMs = savedInstanceState.getLong(STATE_PREVIEW_DEADLINE, 0L)
        }
        applyPreviewIntent(intent, restored = savedInstanceState != null)
        // Only the lock prompt accepts a tap. The transcript itself never takes focus.
        // Kept from create to destroy: the screen going off must hide the words even while this is stopped.
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        ContextCompat.registerReceiver(this, screenReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putLong(STATE_PREVIEW_DEADLINE, previewDeadlineElapsedMs)
    }

    override fun onDestroy() {
        handler.removeCallbacks(tick)
        handler.removeCallbacks(previewClose)
        try {
            unregisterReceiver(screenReceiver)
        } catch (_: IllegalArgumentException) {
        }
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        if (intent != null) {
            setIntent(intent)
            applyPreviewIntent(intent)
            if (started) render(currentOrPreview(LiveCallHub.state()))
        }
    }

    private fun armPreviewClose() {
        handler.removeCallbacks(previewClose)
        if (LiveCallHub.state() != null || previewState == null) return
        val remaining = previewDeadlineElapsedMs - SystemClock.elapsedRealtime()
        if (remaining <= 0L) {
            if (!isFinishing && !isDestroyed) finish()
        } else {
            handler.postDelayed(previewClose, remaining)
        }
    }

    override fun onStart() {
        super.onStart()
        if (LiveCallHub.state() == null && previewState != null) {
            if (NotifyPolicy.isPhoneCallBusy(this) || SystemClock.elapsedRealtime() >= previewDeadlineElapsedMs) {
                finish()
                return
            }
            armPreviewClose()
        }
        started = true
        LiveCallHub.addListener(listener)
        if (previewState == null || LiveCallHub.state() != null) {
            LiveCallHub.surfaceShown(SurfaceKind.PREVIEW, true)
        }
        render(currentOrPreview(LiveCallHub.state()))
        handler.postDelayed(tick, 1_000L)
    }

    override fun onStop() {
        started = false
        handler.removeCallbacks(tick)
        LiveCallHub.removeListener(listener)
        LiveCallHub.surfaceShown(SurfaceKind.PREVIEW, false)
        if (LiveCallHub.state() == null && previewState != null && !isChangingConfigurations && !NotifyPolicy.screenOffOrLocked(this)) {
            finish()
        }
        super.onStop()
    }

    private fun applyPreviewIntent(i: Intent?, restored: Boolean = false) {
        if (i?.getBooleanExtra(EXTRA_PREVIEW_ONLY, false) != true) return
        if (LiveCallHub.state() != null) {
            previewState = null
            previewDeadlineElapsedMs = 0L
            return
        }
        if (NotifyPolicy.isPhoneCallBusy(this)) {
            previewState = null
            previewDeadlineElapsedMs = 0L
            finish()
            return
        }
        if (!restored || previewDeadlineElapsedMs <= 0L) {
            previewDeadlineElapsedMs = SystemClock.elapsedRealtime() + LocalNotices.PREVIEW_MS
        }
        if (SystemClock.elapsedRealtime() >= previewDeadlineElapsedMs) {
            previewState = null
            finish()
            return
        }
        previewState = sampleLiveState(this, i.getLongExtra(EXTRA_PREVIEW_START, System.currentTimeMillis()))
        armPreviewClose()
    }

    private fun currentOrPreview(live: LiveState?): LiveState? {
        if (live != null) {
            if (previewState != null) {
                previewState = null
                previewDeadlineElapsedMs = 0L
                handler.removeCallbacks(previewClose)
                if (started) LiveCallHub.surfaceShown(SurfaceKind.PREVIEW, true)
            }
            return live
        }
        return previewState
    }

    private fun applyInsets() {
        val wide = findViewById<View>(R.id.lpConversation) != null
        val padH = dp(if (wide) 16 else 24)
        val padV = dp(if (wide) 8 else 16)
        root.setPadding(padH, padV, padH, padV)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
            root.setOnApplyWindowInsetsListener { v, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime() or WindowInsets.Type.displayCutout())
                v.setPadding(padH + bars.left, padV + bars.top, padH + bars.right, padV + bars.bottom)
                val typing = insets.isVisible(WindowInsets.Type.ime())
                if (wide) findViewById<View>(R.id.lpActs).visibility = if (typing) View.GONE else View.VISIBLE
                insets
            }
        }
    }

    /** Draws [s]. Ended, taken over or gone: this screen closes (the call screen or a notice takes over). */
    private fun render(s: LiveState?) {
        if (isFinishing || isDestroyed) return
        if (s == null || s.phase == LivePhase.ENDED || s.phase == LivePhase.OWNER_TOOK_OVER) {
            finish()
            return
        }
        if (shownCall != s.call) {
            shownCall = s.call
            rows.clear()
            feed.removeAllViews()
            input.setText("")
        }
        val dir = if (LiveText.isUiRtl(this)) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        if (root.layoutDirection != dir) root.layoutDirection = dir
        val hidden = LiveCallHub.contentHiddenOnLock(this, screenOff)
        name.text = if (hidden) getString(R.string.app_name) else LiveText.callerTitle(this, s)
        sub.text = if (hidden) "" else LiveText.callerSubtitle(this, s)
        sub.visibility = if (sub.text.isBlank()) View.GONE else View.VISIBLE
        val ringing = s.phase == LivePhase.RINGING
        findViewById<View>(R.id.lpConversation)?.visibility = if (ringing && s.noteNotice == null) View.GONE else View.VISIBLE
        findViewById<View>(R.id.lpState).visibility = if (ringing) View.GONE else View.VISIBLE
        if (ringing) renderRing(s, hidden) else renderLive(s, hidden)
        if (shownPhase != s.phase) {
            shownPhase = s.phase
            fadeIn(acts.mapNotNull { it?.box })
        }
    }

    private fun renderRing(s: LiveState, hidden: Boolean) {
        status.text = ""
        dot.visibility = View.GONE
        translate.visibility = View.GONE
        verdictRow.visibility = View.GONE
        feedScroll.visibility = View.INVISIBLE
        wave.setOn(false)
        // Only the app's own words here ("could not decline"), never the call's: shown on a locked phone too.
        val n = s.noteNotice?.let { LiveCallHub.label(this, it) }
        notice.visibility = if (n.isNullOrBlank()) View.GONE else View.VISIBLE
        notice.text = n.orEmpty()
        ask.visibility = View.GONE
        last.visibility = View.VISIBLE
        last.text = if (hidden) LiveCallHub.label(this, "locked_hint") else LiveText.lastCall(this, s)
        last.setTextColor(color(if (!hidden && (s.last?.flag == "scam" || s.last?.flag == "sales")) R.color.bg_warn else R.color.bg_muted))
        setAct(0, "btn_reject", R.drawable.live_ic_phone_down, R.color.bg_bad, R.color.bg_on_bad) { LiveCallHub.act(this, LiveAction.Reject) }
        setAct(1, "btn_ai", R.drawable.live_ic_ai, R.color.bg_accent_soft, R.color.bg_on_accent_soft) { LiveCallHub.act(this, LiveAction.AiNow) }
        setAct(2, "btn_me", R.drawable.live_ic_phone, R.color.bg_good, R.color.bg_on_accent) { LiveCallHub.act(this, LiveAction.Answer) }
        countdown.visibility = View.VISIBLE
        countdown.run(s.startedAtMs, s.ringEndsAtMs)
    }

    private fun renderLive(s: LiveState, hidden: Boolean) {
        countdown.visibility = View.INVISIBLE
        countdown.stop()
        dot.visibility = if (s.aiSpeaking && !hidden) View.GONE else View.VISIBLE
        val elapsed = LiveText.clock(System.currentTimeMillis() - s.startedAtMs)
        val doing = LiveCallHub.label(this, if (s.aiSpeaking) "ai_speaking" else "ai_listening")
        status.text = "$doing · \u2066$elapsed\u2069"
        last.visibility = View.GONE
        // Scam / sales / stall: the same short label as the home card, with a close.
        // An ordinary-call sentence stays. Closing one screen hides the others.
        val mode = if (hidden) null else VerdictBanner.callScreen(s.recordId, s.verdict?.kind)
        if (mode == null) {
            verdictRow.visibility = View.GONE
        } else if (mode == VerdictBanner.SCENARIO) {
            val v = LiveText.verdictLine(s.verdict)
            verdictRow.visibility = if (v.isBlank()) View.GONE else View.VISIBLE
            verdictClose.visibility = View.GONE
            verdict.text = v
            verdictRow.backgroundTintList = ColorStateList.valueOf(color(if (s.verdict?.urgent == true) R.color.bg_warn_soft else R.color.bg_accent_soft))
            verdict.setTextColor(color(if (s.verdict?.urgent == true) R.color.bg_warn else R.color.bg_on_accent_soft))
        } else {
            verdictRow.visibility = View.VISIBLE
            verdictClose.visibility = View.VISIBLE
            verdict.text = VerdictBanner.words(this, mode)
            verdictRow.backgroundTintList = ColorStateList.valueOf(color(if (mode == VerdictBanner.SCAM) R.color.bg_bad_soft else R.color.bg_warn_soft))
            val ink = color(if (mode == VerdictBanner.SCAM) R.color.bg_bad else R.color.bg_warn)
            verdict.setTextColor(ink)
            verdictClose.setTextColor(ink)
        }
        val trOn = s.translateActive && !s.translateDismissed
        translate.visibility = if (s.translateActive && !hidden) View.VISIBLE else View.GONE
        translate.text = LiveCallHub.label(this, "translate")
        translate.backgroundTintList = ColorStateList.valueOf(color(if (trOn) R.color.bg_accent else R.color.bg_surface))
        translate.setTextColor(color(if (trOn) R.color.bg_on_accent else R.color.bg_muted))
        if (hidden) {
            feedScroll.visibility = View.VISIBLE
            showLockedFeed()
            wave.setOn(false)
            ask.visibility = View.GONE
            notice.visibility = View.GONE
        } else {
            feedScroll.visibility = View.VISIBLE
            renderLines(s, trOn)
            wave.setOn(s.aiSpeaking)
            ask.visibility = View.VISIBLE
            input.hint = LiveCallHub.label(this, "btn_tell_ai")
            send.contentDescription = LiveCallHub.label(this, "btn_send")
            val n = s.noteNotice?.let { LiveCallHub.label(this, it) }
            notice.visibility = if (n.isNullOrBlank()) View.GONE else View.VISIBLE
            notice.text = n.orEmpty()
        }
        setAct(0, "btn_hangup", R.drawable.live_ic_phone_down, R.color.bg_bad, R.color.bg_on_bad) {
            if (LiveCallHub.state() == null) finish() else LiveCallHub.act(this, LiveAction.Hangup)
        }
        setAct(1, "btn_minimize", R.drawable.live_ic_minimize, R.color.bg_surface2, R.color.bg_text) {
            if (LiveCallHub.state() != null) LiveCallHub.act(this, LiveAction.Minimize)
            finish()
        }
        setAct(2, "btn_take_over", R.drawable.live_ic_phone, R.color.bg_good, R.color.bg_on_accent) {
            if (LiveCallHub.state() == null) finish() else LiveCallHub.act(this, LiveAction.TakeOver)
        }
    }

    private fun showLockedFeed() {
        if (rows.isNotEmpty() || feed.childCount == 0) {
            rows.clear()
            feed.removeAllViews()
            val t = TextView(this).apply {
                text = LiveCallHub.label(this@CallPreviewActivity, "locked_hint")
                setTextColor(color(R.color.bg_muted))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                gravity = Gravity.CENTER
                setOnClickListener { unlockIfHidden() }
            }
            feed.addView(t, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT))
        }
    }

    /** One row per line id; a new line fades in from below, a changed line is updated in place. */
    private fun renderLines(s: LiveState, trOn: Boolean) {
        if (rows.isEmpty() && feed.childCount > 0) feed.removeAllViews()
        val atBottom = !feedScroll.canScrollVertically(1)
        var added = false
        val ids = s.lines.map { it.id }.toSet()
        val gone = rows.keys.filter { it !in ids }
        for (id in gone) rows.remove(id)?.let { feed.removeView(it.box) }
        for (line in s.lines) {
            val row = rows[line.id] ?: newRow(line.who).also {
                rows[line.id] = it
                feed.addView(it.box)
                fadeIn(listOf(it.box))
                added = true
            }
            bindRow(s, row, line, trOn)
        }
        if (added && atBottom) feedScroll.post { feedScroll.scrollTo(0, feed.height) }
    }

    private fun bindRow(s: LiveState, row: Row, line: LiveLine, trOn: Boolean) {
        val labelKey = when (line.who) {
            Who.CALLER -> "who_caller"
            Who.AI -> "who_ai"
            Who.CARRIER -> "who_carrier"
            Who.OWNER -> "who_owner_note"
        }
        row.who.text = LiveCallHub.label(this, labelKey)
        row.text.text = line.text
        val owner = line.who == Who.OWNER
        val outgoing = owner || line.who == Who.AI
        row.text.setTextColor(color(if (outgoing) R.color.bg_accent else R.color.bg_text))
        row.text.setTextSize(TypedValue.COMPLEX_UNIT_SP, if (owner) 16f else 18f)
        row.who.setTextColor(color(if (outgoing) R.color.bg_accent else R.color.bg_muted))
        val tr = line.tr
        row.tr.visibility = if (trOn && !tr.isNullOrBlank() && !owner) View.VISIBLE else View.GONE
        row.tr.text = tr.orEmpty()
        val note = line.nid?.let { nid -> s.notes.firstOrNull { it.nid == nid } }
        if (owner && note != null) {
            row.mark.visibility = View.VISIBLE
            val (icon, tint) = when (note.status) {
                NoteStatus.SENT -> R.drawable.live_ic_check to R.color.bg_accent
                NoteStatus.DROPPED, NoteStatus.FAILED -> R.drawable.live_ic_alert to R.color.bg_warn
                else -> R.drawable.live_ic_wait to R.color.bg_outline
            }
            row.mark.setImageResource(icon)
            row.mark.imageTintList = ColorStateList.valueOf(color(tint))
        } else {
            row.mark.visibility = View.GONE
        }
    }

    private fun newRow(speaker: Who): Row {
        val outgoing = speaker == Who.AI || speaker == Who.OWNER
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(6), 0, dp(6))
            gravity = if (outgoing) Gravity.END else Gravity.START
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                gravity = if (outgoing) Gravity.END else Gravity.START
                topMargin = dp(6)
                if (outgoing) marginStart = dp(36) else marginEnd = dp(36)
            }
        }
        val head = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val who = TextView(this).apply {
            setTextAppearance(android.R.style.TextAppearance_Material_Caption)
            typeface = android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.NORMAL)
            textDirection = View.TEXT_DIRECTION_LOCALE
        }
        val mark = ImageView(this).apply {
            visibility = View.GONE
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        head.addView(who, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT))
        head.addView(mark, LinearLayout.LayoutParams(dp(14), dp(14)).apply { marginStart = dp(6) })
        // The words keep their own direction (a caller's language is often not the owner's).
        val text = TextView(this).apply {
            textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            textAlignment = View.TEXT_ALIGNMENT_VIEW_START
            setPadding(0, dp(3), 0, 0)
            setLineSpacing(0f, 1.15f)
        }
        val tr = TextView(this).apply {
            textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            textAlignment = View.TEXT_ALIGNMENT_VIEW_START
            setPadding(0, dp(6), 0, 0)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setTextColor(color(R.color.bg_muted))
            visibility = View.GONE
        }
        for (part in listOf(head, text, tr)) {
            box.addView(part, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT))
        }
        return Row(box, who, text, tr, mark)
    }

    private fun setAct(i: Int, key: String, icon: Int, bg: Int, fg: Int, onTap: () -> Unit) {
        val a = acts[i] ?: return
        a.label.text = LiveCallHub.label(this, key)
        a.box.contentDescription = a.label.text
        a.icon.setImageResource(icon)
        a.icon.backgroundTintList = ColorStateList.valueOf(color(bg))
        a.icon.imageTintList = ColorStateList.valueOf(color(fg))
        a.box.setOnClickListener { onTap() }
    }

    private fun sendNote() {
        val text = input.text?.toString().orEmpty()
        if (text.isBlank()) return
        if (LiveCallHub.state() == null && previewState != null) {
            input.setText("")
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(input.windowToken, 0)
            return
        }
        if (LiveCallHub.act(this, LiveAction.SendNote(text))) {
            input.setText("")
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(input.windowToken, 0)
        }
    }

    private fun unlockIfHidden() {
        if (!LiveCallHub.contentHiddenOnLock(this)) return
        val km = getSystemService(KeyguardManager::class.java) ?: return
        km.requestDismissKeyguard(this, null)
    }

    /** Press: shrinks at once, springs back on release (scale only). */
    private fun pressFeedback(v: View) {
        v.setOnTouchListener { view, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> view.animate().scaleX(0.92f).scaleY(0.92f).setDuration(90L).start()
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL ->
                    view.animate().scaleX(1f).scaleY(1f).setDuration(250L).setInterpolator(android.view.animation.OvershootInterpolator(2f)).start()
            }
            false
        }
    }

    /** New rows and buttons: 0.25 s fade and a short rise (opacity and position only). */
    private fun fadeIn(views: List<View>) {
        if (!ValueAnimator.areAnimatorsEnabled()) return
        for (v in views) {
            v.alpha = 0f
            v.translationY = dp(10).toFloat()
            v.animate().alpha(1f).translationY(0f).setDuration(250L).setInterpolator(DecelerateInterpolator()).start()
        }
    }

    private fun color(id: Int): Int = getColor(id)

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    companion object {
        private const val STATE_PREVIEW_DEADLINE = "lp_preview_deadline"
        private const val EXTRA_PREVIEW_START = "bageo_preview_start"
        const val EXTRA_PREVIEW_ONLY = "bageo_preview_only"

        fun previewIntent(ctx: Context, startedAtMs: Long): Intent =
            Intent(ctx, CallPreviewActivity::class.java).apply {
                putExtra(EXTRA_PREVIEW_ONLY, true)
                putExtra(EXTRA_PREVIEW_START, startedAtMs)
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP,
                )
            }

        // The notification's description is not something the caller said.
        internal fun sampleLiveState(ctx: Context, startedAtMs: Long): LiveState {
            val local = Prefs.localized(ctx)
            val locale = LiveText.uiLocale(ctx)
            val taiwan = locale.language == "zh" && (locale.country == "TW" || locale.script == "Hant")
            return LiveState(
                call = "preview-ai-live",
                recordId = null,
                instanceId = 0L,
                phase = LivePhase.AI_ANSWERING,
                mode = "incoming",
                callerNumber = if (taiwan) NotifyPreviewCodec.SAMPLE_CALLER else "+12125550147",
                callerName = "",
                region = if (taiwan) "tw" else "us",
                kind = "mobile",
                last = null,
                lines = listOf(
                    LiveLine("p1", Who.AI, local.getString(R.string.lp_sample_greeting), true, null, null),
                    LiveLine("p2", Who.CALLER, local.getString(R.string.lp_sample_caller), true, null, null),
                    LiveLine("p3", Who.AI, local.getString(R.string.lp_sample_reply), true, null, null),
                ),
                verdict = LiveVerdict(
                    VerdictBanner.SCENARIO, "delivery", local.getString(R.string.lp_sample_topic),
                    null, "high", urgent = false, released = false,
                ),
                aiSpeaking = true,
                startedAtMs = startedAtMs,
                ringEndsAtMs = 0L,
                ownerLang = Prefs.appLanguage(ctx),
                rtl = LiveText.isUiRtl(ctx),
                labels = emptyMap(),
                translateActive = false,
                translateDismissed = false,
                notes = emptyList(),
                noteNotice = null,
            )
        }
    }
}

/** Four bars that rise and fall while the AI speaks; still when it does not or animations are off. */
class LiveWaveView @JvmOverloads constructor(ctx: Context, attrs: AttributeSet? = null) : View(ctx, attrs) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        color = ctx.getColor(R.color.bg_accent)
    }
    private var phase = 0f
    private var animator: ValueAnimator? = null

    fun setOn(on: Boolean) {
        visibility = if (on) VISIBLE else GONE
        if (on && animator == null && ValueAnimator.areAnimatorsEnabled()) {
            animator = ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 1_000L
                repeatCount = ValueAnimator.INFINITE
                addUpdateListener {
                    phase = it.animatedValue as Float
                    invalidate()
                }
                start()
            }
        } else if (!on) {
            animator?.cancel()
            animator = null
        }
    }

    override fun onDetachedFromWindow() {
        animator?.cancel()
        animator = null
        super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
        val bars = 4
        val w = width.toFloat()
        val h = height.toFloat()
        val step = w / bars
        paint.strokeWidth = step * 0.45f
        for (i in 0 until bars) {
            val t = (phase + i * 0.15f) % 1f
            val k = 0.25f + 0.75f * (0.5f - 0.5f * kotlin.math.cos(t * 2f * Math.PI.toFloat()))
            val bh = (h - paint.strokeWidth) * k
            val x = if (layoutDirection == LAYOUT_DIRECTION_RTL) w - (step * i + step / 2) else step * i + step / 2
            canvas.drawLine(x, (h - bh) / 2, x, (h + bh) / 2, paint)
        }
    }
}

/** A thin ring around "Let AI answer" that runs out when the AI picks up. */
class LiveCountdownView @JvmOverloads constructor(ctx: Context, attrs: AttributeSet? = null) : View(ctx, attrs) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        color = ctx.getColor(R.color.bg_accent)
    }
    private val rect = RectF()
    private var startMs = 0L
    private var endMs = 0L
    private var animator: ValueAnimator? = null

    fun run(startMs: Long, endMs: Long) {
        if (this.startMs == startMs && this.endMs == endMs && animator != null) return
        this.startMs = startMs
        this.endMs = endMs
        animator?.cancel()
        val left = (endMs - System.currentTimeMillis()).coerceAtLeast(0L)
        animator = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = left
            addUpdateListener { invalidate() }
            start()
        }
        invalidate()
    }

    fun stop() {
        animator?.cancel()
        animator = null
    }

    override fun onDetachedFromWindow() {
        stop()
        super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
        val total = (endMs - startMs).coerceAtLeast(1L)
        val left = (endMs - System.currentTimeMillis()).coerceIn(0L, total)
        val sweep = 360f * left / total
        val stroke = resources.displayMetrics.density * 2.5f
        paint.strokeWidth = stroke
        rect.set(stroke, stroke, width - stroke, height - stroke)
        val sign = if (layoutDirection == LAYOUT_DIRECTION_RTL) -1f else 1f
        canvas.drawArc(rect, -90f, sign * sweep, false, paint)
    }
}
