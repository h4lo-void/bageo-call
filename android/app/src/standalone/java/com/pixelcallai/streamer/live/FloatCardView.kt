// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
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
 * The expanded call card: conversation, translation, the AI's verdict, the
 * "tell AI" box, take over, hang up, collapse. Everything shown is call data
 * and is only ever set as plain text.
 */
@SuppressLint("ViewConstructor")
class FloatCardView(ctx: Context, private val actions: Actions) : LinearLayout(ctx) {
    interface Actions {
        fun collapse()
        fun hangUp()
        fun takeOver()
        fun sendNote(text: String): Boolean
        fun setTranslate(on: Boolean)
        fun wantFocus()
        fun labelClosed()
    }

    private val dp = resources.displayMetrics.density
    private val who: TextView
    private val state: TextView
    private val translate: TextView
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

    init {
        orientation = VERTICAL
        val pad = (16 * dp).toInt()
        setPadding(pad, (14 * dp).toInt(), pad, pad)
        LayoutInflater.from(ctx).inflate(R.layout.ov_card, this, true)
        who = findViewById(R.id.ov_who)
        state = findViewById(R.id.ov_state)
        translate = findViewById(R.id.ov_translate)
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
        val icon = context.getDrawable(R.drawable.ov_ic_translate)?.mutate()
        icon?.setBounds(0, 0, (16 * dp).toInt(), (16 * dp).toInt())
        translate.setCompoundDrawablesRelative(icon, null, null, null)

        findViewById<View>(R.id.ov_collapse).setOnClickListener { actions.collapse() }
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
        // The window only takes keyboard focus once the owner reaches for the box.
        input.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_DOWN) actions.wantFocus()
            false
        }
        for (b in listOf(hangup, take, send, translate)) pressFeedback(b)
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
        val dir = if (s.rtl) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        if (layoutDirection != dir) layoutDirection = dir
        val bidi = BidiFormatter.getInstance(s.rtl)
        val name = s.callerName.trim().ifEmpty { s.callerNumber.trim() }.ifEmpty { l("ring_unknown") }
        who.text = bidi.unicodeWrap(name)
        state.text = l(if (s.aiSpeaking) "ai_speaking" else "ai_listening")

        val mode = VerdictBanner.callScreen(s.recordId, s.verdict?.kind)
        if (mode == null) {
            verdictRow.visibility = GONE
        } else if (mode == VerdictBanner.SCENARIO) {
            val v = s.verdict
            val line = listOfNotNull(v?.headline?.takeIf { it.isNotBlank() }, v?.advice?.takeIf { it.isNotBlank() }).joinToString(" · ")
            verdictRow.visibility = if (line.isBlank()) GONE else VISIBLE
            verdictClose.visibility = GONE
            verdict.text = line
            verdict.setTextColor(if (tint == CapsuleTint.URGENT) 0xFFFFD08A.toInt() else 0xCCFFFFFF.toInt())
        } else {
            verdictRow.visibility = VISIBLE
            verdictClose.visibility = VISIBLE
            verdict.text = VerdictBanner.words(context, mode)
            val ink = if (mode == VerdictBanner.SCAM) 0xFFFFB4A8.toInt() else 0xFFFFD08A.toInt()
            verdict.setTextColor(ink)
            verdictClose.setTextColor(ink)
        }

        translateOn = !s.translateDismissed
        if (s.translateActive) {
            translate.visibility = VISIBLE
            translate.text = l("translate")
            translate.alpha = if (translateOn) 1f else 0.55f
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
        findViewById<View>(R.id.ov_collapse).contentDescription = l("btn_collapse")
        send.contentDescription = l("btn_send")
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
                    tv.animate().alpha(1f).translationY(0f).setDuration(250).start()
                }
            }
            tv.text = lineText(s, line, l, showTr)
        }
        if (added && atBottom) feedScroll.post { feedScroll.fullScroll(View.FOCUS_DOWN) }
    }

    private fun lineView(outgoing: Boolean): TextView = TextView(context).apply {
        setBackgroundResource(R.drawable.live_bg_chip)
        backgroundTintList = android.content.res.ColorStateList.valueOf(if (outgoing) 0xFF244946.toInt() else 0x20FFFFFF)
        val x = (12 * dp).toInt()
        val y = (8 * dp).toInt()
        setPadding(x, y, x, y)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14.5f)
        setTextColor(0xEBFFFFFF.toInt())
        setLineSpacing(0f, 1.15f)
        textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        textAlignment = View.TEXT_ALIGNMENT_VIEW_START
        layoutParams = LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            gravity = if (outgoing) android.view.Gravity.END else android.view.Gravity.START
            if (outgoing) marginStart = x else marginEnd = x
            topMargin = y
        }
    }

    private fun lineText(s: LiveState, line: LiveLine, l: (String) -> String, showTr: Boolean): CharSequence {
        val sb = SpannableStringBuilder()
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
        sb.setSpan(RelativeSizeSpan(0.78f), labelStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        sb.setSpan(ForegroundColorSpan(0xCCFFFFFF.toInt()), labelStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        sb.append('\n')
        val bodyStart = sb.length
        // Caller and AI text keep their own direction; the label follows the owner's language.
        sb.append(BidiFormatter.getInstance(s.rtl).unicodeWrap(line.text))
        if (line.who == Who.OWNER) {
            sb.setSpan(ForegroundColorSpan(0xFFB6F3E9.toInt()), bodyStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        val tr = line.tr
        if (showTr && !tr.isNullOrBlank() && tr != line.text) {
            sb.append('\n')
            val trStart = sb.length
            sb.append(BidiFormatter.getInstance(s.rtl).unicodeWrap(tr))
            sb.setSpan(RelativeSizeSpan(0.85f), trStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            sb.setSpan(ForegroundColorSpan(0xA6FFFFFF.toInt()), trStart, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        return sb
    }

    fun clearLines() {
        lineViews.clear()
        feed.removeAllViews()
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
