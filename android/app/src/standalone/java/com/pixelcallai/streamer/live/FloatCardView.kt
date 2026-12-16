// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.content.res.ColorStateList
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.text.style.RelativeSizeSpan
import android.util.TypedValue
import android.view.KeyEvent
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.text.BidiFormatter
import com.pixelcallai.streamer.CallAudioService
import com.pixelcallai.streamer.R
import com.pixelcallai.streamer.VerdictBanner

/**
 * Layer 2 expanded call card: caller identity, live status and ticking timer,
 * latest conversation lines with translation, verdict chip, "tell AI" input,
 * take over, hang up, expand to full screen, collapse. Shared by both the
 * Android 16 status-bar chip sheet ([CallQuickCardActivity]) and the fallback
 * overlay ([FloatSurface]). Everything shown is call data set as plain text.
 */
@SuppressLint("ViewConstructor")
class FloatCardView(ctx: Context, private val actions: Actions) : LinearLayout(ctx) {
    interface Actions {
        fun collapse()
        fun openFullScreen()
        fun hangUp()
        fun takeOver()
        fun sendNote(text: String): Boolean
        fun setTranslate(on: Boolean)
        fun wantFocus()
        fun labelClosed()
    }

    private val dp = resources.displayMetrics.density
    private val headerInfo: View
    private val avatar: View
    private val who: TextView
    private val dot: View
    private val wave: LiveWaveView
    private val state: TextView
    private val translate: TextView
    private val expand: ImageButton
    private val collapse: ImageButton
    private val verdictRow: LinearLayout
    private val verdict: TextView
    private val verdictClose: Button
    private val feedScroll: ScrollView
    private val feed: LinearLayout
    private val notice: TextView
    val input: EditText
    private val send: ImageButton
    private val hangup: TextView
    private val take: TextView
    private val lineViews = linkedMapOf<String, TextView>()
    private var translateOn = true
    private var lastState: LiveState? = null
    private var lastLabeler: ((String) -> String)? = null

    init {
        orientation = VERTICAL
        val pad = (16 * dp).toInt()
        setPadding(pad, (14 * dp).toInt(), pad, pad)
        LayoutInflater.from(ctx).inflate(R.layout.ov_card, this, true)
        headerInfo = findViewById(R.id.ov_header_info)
        avatar = findViewById(R.id.ov_avatar)
        who = findViewById(R.id.ov_who)
        dot = findViewById(R.id.ov_dot)
        wave = findViewById(R.id.ov_wave)
        state = findViewById(R.id.ov_state)
        translate = findViewById(R.id.ov_translate)
        expand = findViewById(R.id.ov_expand)
        collapse = findViewById(R.id.ov_collapse)
        verdictRow = findViewById(R.id.ov_verdict_row)
        verdict = findViewById(R.id.ov_verdict)
        verdictClose = findViewById(R.id.ov_verdict_close)
        verdictClose.setOnClickListener {
            val id = LiveCallHub.state()?.recordId ?: return@setOnClickListener
            val snap = VerdictBanner.visible(id) ?: return@setOnClickListener
            CallAudioService.dismissLabel(snap.callId, snap.tag)
            actions.labelClosed()
        }
        feedScroll = findViewById(R.id.ov_feed_scroll)
        feed = findViewById(R.id.ov_feed)
        notice = findViewById(R.id.ov_notice)
        input = findViewById(R.id.ov_input)
        send = findViewById(R.id.ov_send)
        hangup = findViewById(R.id.ov_hangup)
        take = findViewById(R.id.ov_take)

        setButtonIcon(hangup, R.drawable.live_ic_phone_down, ctx.getColor(R.color.bg_on_bad))
        setButtonIcon(take, R.drawable.live_ic_phone, ctx.getColor(R.color.bg_on_accent))

        // Tapping header, expand button, or the transcript opens Layer 3 (full-screen call screen).
        headerInfo.setOnClickListener { actions.openFullScreen() }
        avatar.setOnClickListener { actions.openFullScreen() }
        expand.setOnClickListener { actions.openFullScreen() }
        feed.setOnClickListener { actions.openFullScreen() }
        collapse.setOnClickListener { actions.collapse() }
        hangup.setOnClickListener { actions.hangUp() }
        take.setOnClickListener { actions.takeOver() }
        translate.setOnClickListener { actions.setTranslate(!translateOn) }
        send.setOnClickListener { submit() }
        input.setOnEditorActionListener { _, id, ev ->
            if (id == EditorInfo.IME_ACTION_SEND ||
                (ev?.keyCode == KeyEvent.KEYCODE_ENTER && ev.action == KeyEvent.ACTION_UP)
            ) {
                submit()
                true
            } else {
                false
            }
        }
        // The overlay window only takes keyboard focus once the owner reaches for the box.
        input.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_DOWN) actions.wantFocus()
            false
        }
        for (b in listOf(hangup, take, send, translate, expand, collapse)) pressFeedback(b)
    }

    /** Configures the feed height for a wrap-content sheet ([CallQuickCardActivity]). */
    fun setSheetFeedHeight(maxHeightPx: Int) {
        val lp = feedScroll.layoutParams as LayoutParams
        lp.weight = 0f
        lp.height = maxHeightPx
        feedScroll.layoutParams = lp
    }

    private fun setButtonIcon(tv: TextView, resId: Int, tint: Int) {
        val icon = context.getDrawable(resId)?.mutate() ?: return
        val sz = (18 * dp).toInt()
        icon.setBounds(0, 0, sz, sz)
        icon.setTint(tint)
        tv.setCompoundDrawablesRelative(icon, null, null, null)
    }

    private fun submit() {
        val text = input.text?.toString().orEmpty()
        if (text.isBlank()) return
        if (actions.sendNote(text)) input.setText("")
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun pressFeedback(v: View) {
        v.setOnTouchListener { view, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> view.animate().scaleX(0.95f).scaleY(0.95f).setDuration(90).start()
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL ->
                    view.animate().scaleX(1f).scaleY(1f).setDuration(180).start()
            }
            false
        }
    }

    fun bind(s: LiveState, l: (String) -> String, tint: CapsuleTint, animate: Boolean) {
        lastState = s
        lastLabeler = l
        val uiRtl = LiveText.isUiRtl(context)
        val dir = if (uiRtl) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        if (layoutDirection != dir) layoutDirection = dir
        val bidi = BidiFormatter.getInstance(uiRtl)
        val name = LiveText.callerTitle(context, s).ifBlank { l("ring_unknown") }
        who.text = bidi.unicodeWrap(name)
        bindStatus(s, l)

        val mode = VerdictBanner.callScreen(s.recordId, s.verdict?.kind)
        if (mode == null) {
            verdictRow.visibility = GONE
        } else if (mode == VerdictBanner.SCENARIO) {
            val v = s.verdict
            val line = listOfNotNull(v?.headline?.takeIf { it.isNotBlank() }, v?.advice?.takeIf { it.isNotBlank() }).joinToString(" · ")
            verdictRow.visibility = if (line.isBlank()) GONE else VISIBLE
            verdictClose.visibility = GONE
            verdict.text = line
            val bg = if (tint == CapsuleTint.URGENT) R.color.bg_warn_soft else R.color.bg_accent_soft
            val fg = if (tint == CapsuleTint.URGENT) R.color.bg_warn else R.color.bg_on_accent_soft
            verdictRow.backgroundTintList = ColorStateList.valueOf(context.getColor(bg))
            verdict.setTextColor(context.getColor(fg))
        } else {
            verdictRow.visibility = VISIBLE
            verdictClose.visibility = VISIBLE
            verdict.text = VerdictBanner.words(context, mode)
            val bg = if (mode == VerdictBanner.SCAM) R.color.bg_bad_soft else R.color.bg_warn_soft
            val fg = if (mode == VerdictBanner.SCAM) R.color.bg_bad else R.color.bg_warn
            verdictRow.backgroundTintList = ColorStateList.valueOf(context.getColor(bg))
            val ink = context.getColor(fg)
            verdict.setTextColor(ink)
            verdictClose.setTextColor(ink)
        }

        translateOn = !s.translateDismissed
        if (s.translateActive) {
            translate.visibility = VISIBLE
            translate.text = l("translate")
            val bg = context.getColor(if (translateOn) R.color.bg_accent else R.color.bg_surface2)
            val fg = context.getColor(if (translateOn) R.color.bg_on_accent else R.color.bg_muted)
            translate.backgroundTintList = ColorStateList.valueOf(bg)
            translate.setTextColor(fg)
            val icon = context.getDrawable(R.drawable.ov_ic_translate)?.mutate()
            icon?.setBounds(0, 0, (15 * dp).toInt(), (15 * dp).toInt())
            icon?.setTint(fg)
            translate.setCompoundDrawablesRelative(icon, null, null, null)
            translate.isSelected = translateOn
        } else {
            translate.visibility = GONE
        }

        bindLines(s, l, animate)

        val notes = s.noteNotice
        if (notes != null) {
            notice.visibility = VISIBLE
            notice.text = l(notes)
        } else {
            notice.visibility = GONE
        }
        input.hint = l("btn_tell_ai")
        hangup.text = l("btn_hangup")
        take.text = l("btn_take_over")
        expand.contentDescription = l("btn_view").ifBlank { context.getString(R.string.lp_btn_view) }
        collapse.contentDescription = l("btn_collapse")
        send.contentDescription = l("btn_send")
    }

    /** Updates the live call duration timer every second without re-rendering lines. */
    fun tick() {
        val s = lastState ?: return
        val l = lastLabeler ?: return
        bindStatus(s, l)
    }

    private fun bindStatus(s: LiveState, l: (String) -> String) {
        dot.visibility = if (s.aiSpeaking) GONE else VISIBLE
        wave.setOn(s.aiSpeaking)
        val doing = l(if (s.aiSpeaking) "ai_speaking" else "ai_listening")
        val elapsed = if (s.startedAtMs > 0) LiveText.clock(System.currentTimeMillis() - s.startedAtMs) else ""
        state.text = if (elapsed.isNotEmpty()) "$doing · \u2066$elapsed\u2069" else doing
    }

    private fun bindLines(s: LiveState, l: (String) -> String, animate: Boolean) {
        val atBottom = !feedScroll.canScrollVertically(1)
        val showTr = s.translateActive && !s.translateDismissed
        val shown = s.lines.takeLast(MAX_LINES)
        val keep = shown.map { it.id }.toSet()
        val gone = lineViews.keys.filter { it !in keep }
        for (id in gone) lineViews.remove(id)?.let { feed.removeView(it) }
        var added = false
        for ((index, line) in shown.withIndex()) {
            var tv = lineViews[line.id]
            if (tv == null) {
                tv = lineView(line.who == Who.AI || line.who == Who.OWNER)
                lineViews[line.id] = tv
                feed.addView(tv, index.coerceAtMost(feed.childCount))
                added = true
                if (animate && ValueAnimator.areAnimatorsEnabled()) {
                    tv.alpha = 0f
                    tv.translationY = 8 * dp
                    tv.animate().alpha(1f).translationY(0f).setDuration(220).start()
                }
            }
            tv.text = lineText(s, line, l, showTr)
        }
        if (added && atBottom) feedScroll.post { feedScroll.scrollTo(0, feed.height) }
    }

    private fun lineView(outgoing: Boolean): TextView = TextView(context).apply {
        val x = (24 * dp).toInt()
        val y = (10 * dp).toInt()
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        setTextColor(context.getColor(if (outgoing) R.color.bg_accent else R.color.bg_text))
        setLineSpacing(0f, 1.15f)
        textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        textAlignment = if (outgoing) View.TEXT_ALIGNMENT_VIEW_END else View.TEXT_ALIGNMENT_VIEW_START
        setOnClickListener { actions.openFullScreen() }
        layoutParams = LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            gravity = if (outgoing) android.view.Gravity.END else android.view.Gravity.START
            if (outgoing) marginStart = x else marginEnd = x
            topMargin = y
        }
    }

    private fun lineText(s: LiveState, line: LiveLine, l: (String) -> String, showTr: Boolean): CharSequence {
        val sb = SpannableStringBuilder()
        val outgoing = line.who == Who.AI || line.who == Who.OWNER
        val label = when (line.who) {
            Who.CALLER -> l("who_caller")
            Who.AI -> l("who_ai")
            Who.CARRIER -> l("who_carrier")
            Who.OWNER -> l("who_owner_note")
        }
        val labelStart = sb.length
        sb.append(label)
        if (line.who == Who.OWNER) {
            val status = s.notes.firstOrNull { it.nid == line.nid }?.status
            noteStatusKey(status)?.let { sb.append(" · ").append(l(it)) }
        }
        val labelColor = context.getColor(if (outgoing) R.color.bg_accent else R.color.bg_muted)
        sb.setSpan(RelativeSizeSpan(0.76f), labelStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        sb.setSpan(ForegroundColorSpan(labelColor), labelStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        sb.append('\n')
        val bodyStart = sb.length
        val bidi = BidiFormatter.getInstance(LiveText.isUiRtl(context))
        sb.append(bidi.unicodeWrap(line.text))
        if (line.who == Who.OWNER) {
            sb.setSpan(ForegroundColorSpan(context.getColor(R.color.bg_accent)), bodyStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        val tr = line.tr
        if (showTr && !tr.isNullOrBlank() && tr != line.text) {
            sb.append('\n')
            val trStart = sb.length
            sb.append(bidi.unicodeWrap(tr))
            sb.setSpan(RelativeSizeSpan(0.86f), trStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            sb.setSpan(ForegroundColorSpan(context.getColor(R.color.bg_muted)), trStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        return sb
    }

    fun clearLines() {
        lineViews.clear()
        feed.removeAllViews()
    }

    fun stopWave() {
        wave.setOn(false)
    }

    companion object {
        const val MAX_LINES = 30

        fun noteStatusKey(status: NoteStatus?): String? = when (status) {
            NoteStatus.SENDING, NoteStatus.QUEUED -> "note_waiting"
            NoteStatus.SENT -> "note_sent"
            NoteStatus.DROPPED -> "note_dropped"
            NoteStatus.FAILED -> "note_send_failed"
            null -> null
        }
    }
}
