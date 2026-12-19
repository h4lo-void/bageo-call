// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.telecom.Call
import android.telecom.PhoneAccountHandle
import android.telecom.TelecomManager
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.text.style.RelativeSizeSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.graphics.drawable.GradientDrawable
import android.widget.Button
import android.widget.EditText
import android.widget.GridLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/**
 * Lockscreen-capable native call & dialpad UI for Android Standalone edition,
 * styled to match Bageo's warm paper/ink design system:
 * - `incoming_whitelist`: direct ring on THIS phone ([接聽] / [交給 AI 接] / [掛斷])
 * - `incoming`: a call that rings for the owner through [OwnerRing] ([接聽] / [掛斷]); works
 *   without CallAudioService
 * - `urgent_prompt`: urgent AI escalation popup ([立刻接手通話] / [讓 AI 請他留話])
 * - `in_call`: owner active call controls ([擴音] / [靜音] / [鍵盤] / [掛斷])
 * - `dialer`: clean native dialpad with dual-SIM selector ([撥出])
 */
class OwnerCallActivity : Activity() {
    private lateinit var rootLayout: View
    private lateinit var badgeText: TextView
    private lateinit var avatarWrap: View
    private lateinit var avatarText: TextView
    private lateinit var titleText: TextView
    private lateinit var subtitleText: TextView
    private lateinit var verdictRow: LinearLayout
    private lateinit var verdictText: TextView
    private lateinit var reasonCard: View
    private lateinit var reasonText: TextView

    private lateinit var incomingWhitelistPanel: View
    private lateinit var urgentPromptPanel: View
    private lateinit var inCallPanel: View
    private lateinit var dialerPanel: View
    private lateinit var inCallDtmfGrid: GridLayout

    private lateinit var btnSpeaker: Button
    private lateinit var btnMute: Button
    private lateinit var btnKeypad: Button
    private lateinit var dialInput: EditText
    private lateinit var dialSimContainer: LinearLayout
    private lateinit var btnDialPlace: Button

    private lateinit var dialGrid: GridLayout
    private var currentMode = MODE_IN_CALL
    private var callerId = ""
    private var callerName = ""
    private var reason = ""
    private var urgentId = ""
    /** The AI could not take this ringing call and gave it back to the owner. */
    private var aiMissed = false
    private var selectedSubId: Int? = null
    private var showDtmfPad = false
    /**
     * The call this screen shows (its instance in [SilentInCallService]; 0 = not known yet,
     * then the first call it sees). Its buttons act on this call only, and it closes only
     * when this call ends.
     */
    private var shownCall = 0L
    /** When "answer" went out ([SystemClock.uptimeMillis]); 0 = not waiting for the call to come up. */
    private var answerSentAt = 0L
    private var resumed = false
    private var previewOnly = false
    private var previewDeadlineElapsedMs = 0L

    private val handler = Handler(Looper.getMainLooper())
    private val previewCloseRunnable = Runnable {
        if (!isFinishing && !isDestroyed && previewOnly) finish()
    }
    private val tickRunnable = object : Runnable {
        override fun run() {
            if (isFinishing || isDestroyed) return
            updateLiveState()
            handler.postDelayed(this, 500L)
        }
    }

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(AppLook.wrap(newBase))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        }
        setContentView(R.layout.activity_owner_call)

        rootLayout = findViewById(R.id.ocRoot)
        badgeText = findViewById(R.id.ocBadge)
        avatarWrap = findViewById(R.id.ocAvatarWrap)
        avatarText = findViewById(R.id.ocAvatarText)
        titleText = findViewById(R.id.ocTitle)
        subtitleText = findViewById(R.id.ocSubtitle)
        verdictRow = findViewById(R.id.ocVerdict)
        verdictText = findViewById(R.id.ocVerdictText)
        findViewById<Button>(R.id.ocVerdictClose).setOnClickListener {
            VerdictBanner.visible(liveRecordId())?.let { snap ->
                CallAudioService.dismissLabel(snap.callId, snap.tag)
            }
            paintVerdict()
        }
        reasonCard = findViewById(R.id.ocReasonCard)
        reasonText = findViewById(R.id.ocReasonText)

        incomingWhitelistPanel = findViewById(R.id.ocPanelIncomingWhitelist)
        urgentPromptPanel = findViewById(R.id.ocPanelUrgentPrompt)
        inCallPanel = findViewById(R.id.ocPanelInCall)
        dialerPanel = findViewById(R.id.ocPanelDialer)
        inCallDtmfGrid = findViewById(R.id.ocDtmfGrid)
        dialGrid = findViewById(R.id.ocDialGrid)

        btnSpeaker = findViewById(R.id.ocBtnSpeaker)
        btnMute = findViewById(R.id.ocBtnMute)
        btnKeypad = findViewById(R.id.ocBtnKeypad)
        listOf(btnSpeaker, btnMute, btnKeypad).forEach { fitWordsOnLayout(it) }
        dialInput = findViewById(R.id.ocDialInput)
        dialSimContainer = findViewById(R.id.ocSimRow)
        btnDialPlace = findViewById(R.id.ocBtnDialPlace)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP) {
            dialInput.showSoftInputOnFocus = false
        }
        applyEdgeToEdgeInsets()
        wireButtons()
        setupDialpads()
        if (savedInstanceState != null) restoreState(savedInstanceState)
        applyIntent(intent, restored = savedInstanceState != null)
        if (savedInstanceState != null) {
            // The mode, caller and waiting state this screen had reached (answered, taken over,
            // dialled) win over the intent that first opened it; the live call snapshot
            // (updateLiveState) then corrects whatever changed while it was being re-created.
            currentMode = savedInstanceState.getString(STATE_MODE) ?: currentMode
            callerId = savedInstanceState.getString(STATE_CALLER_ID) ?: callerId
            callerName = savedInstanceState.getString(STATE_CALLER_NAME) ?: callerName
            if (answerSentAt != 0L) findViewById<Button>(R.id.ocBtnWlAnswer).isEnabled = false
            populateSimChips()
            renderMode()
        }
        // A notification button that opened this screen: answer or take over now. Not again
        // when the screen is only re-created (rotation).
        if (savedInstanceState == null) doRequested(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_MODE, currentMode)
        outState.putString(STATE_CALLER_ID, callerId)
        outState.putString(STATE_CALLER_NAME, callerName)
        outState.putBoolean(STATE_DTMF, showDtmfPad)
        outState.putLong(STATE_CALL, shownCall)
        outState.putLong(STATE_ANSWER_AT, answerSentAt)
        outState.putInt(STATE_SUB, selectedSubId ?: -1)
        outState.putBoolean(STATE_PREVIEW_ONLY, previewOnly)
        outState.putLong(STATE_PREVIEW_DEADLINE, previewDeadlineElapsedMs)
    }

    private fun restoreState(s: Bundle) {
        showDtmfPad = s.getBoolean(STATE_DTMF, false)
        shownCall = s.getLong(STATE_CALL, 0L)
        answerSentAt = s.getLong(STATE_ANSWER_AT, 0L)
        selectedSubId = s.getInt(STATE_SUB, -1).takeIf { it >= 0 }
        previewOnly = s.getBoolean(STATE_PREVIEW_ONLY, false)
        previewDeadlineElapsedMs = s.getLong(STATE_PREVIEW_DEADLINE, 0L)
    }

    private fun applyEdgeToEdgeInsets() {
        val padH = dp(20)
        val landscape = isLandscape()
        val baseTop = dp(if (landscape) 8 else 18)
        val baseBottom = dp(if (landscape) 8 else 20)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
            rootLayout.setOnApplyWindowInsetsListener { v, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                v.setPadding(padH + bars.left, baseTop + bars.top, padH + bars.right, baseBottom + bars.bottom)
                insets
            }
        }
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        if (intent != null) {
            setIntent(intent)
            applyIntent(intent)
            doRequested(intent)
        }
    }

    /**
     * What a notification button asked for ([OwnerRing.EXTRA_DO]), done once this screen is
     * up, so the owner always has the call controls and the hang-up button.
     */
    private fun doRequested(i: Intent) {
        val what = i.getStringExtra(OwnerRing.EXTRA_DO).orEmpty()
        if (what.isEmpty()) return
        i.removeExtra(OwnerRing.EXTRA_DO)
        when (what) {
            OwnerRing.DO_ANSWER_RING, OwnerRing.DO_ANSWER_WHITELIST -> sendAnswer()
            OwnerRing.DO_TAKEOVER -> takeOver()
        }
    }

    /**
     * Answer this screen's call. The screen keeps ringing until the system reports the call
     * up, then shows the call controls; still ringing after a while, it says so.
     */
    private fun sendAnswer() {
        if (currentMode == MODE_INCOMING) {
            OwnerRing.answer(this, openScreen = false, instanceId = shownCall)
        } else {
            CallAudioService.answerWhitelistForOwner(this, shownCall, fromScreen = true)
        }
        answerSentAt = SystemClock.uptimeMillis()
        findViewById<Button>(R.id.ocBtnWlAnswer).isEnabled = false
        updateLiveState()
    }

    private fun takeOver() {
        CallAudioService.requestOwnerTakeover(this, urgentId.takeIf { it.isNotBlank() }, shownCall, fromScreen = true)
        currentMode = MODE_IN_CALL
        renderMode()
    }

    private fun isCallBusyForPreview(): Boolean =
        CallAudioService.isAnyCallBusy() ||
            OwnerRing.isHandedToOwner() ||
            com.pixelcallai.streamer.live.NotifyPolicy.isPhoneCallBusy(this)

    private fun armPreviewClose() {
        handler.removeCallbacks(previewCloseRunnable)
        if (!previewOnly) return
        val remaining = previewDeadlineElapsedMs - SystemClock.elapsedRealtime()
        if (remaining <= 0L) {
            if (!isFinishing && !isDestroyed) finish()
        } else {
            handler.postDelayed(previewCloseRunnable, remaining)
        }
    }

    override fun onResume() {
        super.onResume()
        if (previewOnly) {
            if (isCallBusyForPreview() || SystemClock.elapsedRealtime() >= previewDeadlineElapsedMs) {
                finish()
                return
            }
            armPreviewClose()
        }
        resumed = true
        if (!previewOnly) OwnerRing.setCallScreenShowing(shownCall)
        handler.removeCallbacks(tickRunnable)
        handler.post(tickRunnable)
    }

    override fun onPause() {
        handler.removeCallbacks(tickRunnable)
        resumed = false
        if (!previewOnly) OwnerRing.setCallScreenShowing(null)
        super.onPause()
    }

    override fun onStop() {
        if (previewOnly && !isChangingConfigurations && !com.pixelcallai.streamer.live.NotifyPolicy.screenOffOrLocked(this)) {
            finish()
        }
        super.onStop()
    }

    override fun onDestroy() {
        handler.removeCallbacks(tickRunnable)
        handler.removeCallbacks(previewCloseRunnable)
        super.onDestroy()
    }

    private fun applyIntent(i: Intent, restored: Boolean = false) {
        if (i.getBooleanExtra(EXTRA_PREVIEW_ONLY, false)) {
            if (isCallBusyForPreview()) {
                if (previewOnly || shownCall == 0L) finish()
                return
            }
            previewOnly = true
            if (!restored || previewDeadlineElapsedMs <= 0L) {
                previewDeadlineElapsedMs = SystemClock.elapsedRealtime() + com.pixelcallai.streamer.live.LocalNotices.PREVIEW_MS
            }
            armPreviewClose()
        } else {
            previewOnly = false
            previewDeadlineElapsedMs = 0L
            handler.removeCallbacks(previewCloseRunnable)
        }
        currentMode = i.getStringExtra("mode")?.takeIf { it.isNotBlank() } ?: MODE_IN_CALL
        val call = i.getLongExtra(OwnerRing.EXTRA_CALL, 0L)
        if (call != 0L && call != shownCall) {
            // Another call: nothing of the previous one's answer carries over.
            shownCall = call
            answerSentAt = 0L
            findViewById<Button>(R.id.ocBtnWlAnswer).isEnabled = true
        }
        if (currentMode == MODE_DIALER || previewOnly) shownCall = 0L
        if (resumed && !previewOnly) OwnerRing.setCallScreenShowing(shownCall)
        callerId = i.getStringExtra("caller_id").orEmpty()
        callerName = i.getStringExtra("caller_name").orEmpty()
        reason = i.getStringExtra("reason").orEmpty()
        urgentId = i.getStringExtra("urgent_id").orEmpty()
        aiMissed = i.getBooleanExtra("ai_missed", false)
        val dialPrefill = dialableNumber(i.getStringExtra("dial_number"))
        if (!restored && currentMode == MODE_DIALER && dialPrefill.isNotBlank()) {
            dialInput.setText(dialPrefill)
            dialInput.setSelection(dialPrefill.length)
        }
        renderMode()
    }

    private fun tapHaptic(v: View) {
        v.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
    }

    private fun wireButtons() {
        findViewById<Button>(R.id.ocBtnWlAnswer).setOnClickListener { v ->
            tapHaptic(v)
            if (previewOnly) finish() else sendAnswer()
        }
        findViewById<Button>(R.id.ocBtnWlHandAi).setOnClickListener { v ->
            tapHaptic(v)
            if (!previewOnly) CallAudioService.handWhitelistToAi(this, shownCall)
            finish()
        }
        findViewById<Button>(R.id.ocBtnWlReject).setOnClickListener { v ->
            tapHaptic(v)
            if (!previewOnly) {
                if (currentMode == MODE_INCOMING) {
                    OwnerRing.decline(this, shownCall)
                } else {
                    CallAudioService.rejectWhitelistForOwner(this, shownCall)
                }
            }
            finish()
        }
        findViewById<Button>(R.id.ocBtnUrgentTake).setOnClickListener { v ->
            tapHaptic(v)
            if (previewOnly) finish() else takeOver()
        }
        findViewById<Button>(R.id.ocBtnUrgentDecline).setOnClickListener { v ->
            tapHaptic(v)
            if (!previewOnly) CallAudioService.declineUrgentPrompt(this, urgentId)
            finish()
        }
        findViewById<Button>(R.id.ocBtnInCallHangup).setOnClickListener { v ->
            tapHaptic(v)
            if (!previewOnly) CallAudioService.hangupActiveCall(this, shownCall)
            finish()
        }
        btnSpeaker.setOnClickListener { v ->
            tapHaptic(v)
            val now = SilentInCallService.ownerCallSnapshot()?.speakerOn ?: false
            SilentInCallService.setSpeakerphone(!now)
            updateLiveState()
        }
        btnMute.setOnClickListener { v ->
            tapHaptic(v)
            val now = SilentInCallService.ownerCallSnapshot()?.micMuted ?: false
            SilentInCallService.setOwnerMuted(!now)
            updateLiveState()
        }
        btnKeypad.setOnClickListener { v ->
            tapHaptic(v)
            showDtmfPad = !showDtmfPad
            inCallDtmfGrid.visibility = if (showDtmfPad) View.VISIBLE else View.GONE
            styleToggleButton(btnKeypad, showDtmfPad)
            placeActions()
        }
        val backBtn = findViewById<Button>(R.id.ocBtnDialBack)
        backBtn.setOnClickListener { v ->
            tapHaptic(v)
            val s = dialInput.text.toString()
            if (s.isNotEmpty()) {
                dialInput.setText(s.dropLast(1))
                dialInput.setSelection(dialInput.text.length)
            }
        }
        backBtn.setOnLongClickListener { v ->
            v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            dialInput.setText("")
            true
        }
        findViewById<Button>(R.id.ocBtnDialClose).setOnClickListener { v ->
            tapHaptic(v)
            finish()
        }
        btnDialPlace.setOnClickListener { v ->
            tapHaptic(v)
            placeManualCall()
        }
    }

    private fun styleToggleButton(btn: Button, active: Boolean) {
        btn.setBackgroundResource(if (active) R.drawable.bg_btn_active else R.drawable.bg_btn_secondary)
        btn.setTextColor(getColor(if (active) R.color.bg_on_accent else R.color.bg_on_secondary))
        fitWords(btn)
    }

    private val baseTextPx = HashMap<TextView, Float>()

    private fun fitWords(@Suppress("UNUSED_PARAMETER") btn: TextView) = fitCallButtons()

    /**
     * Shrink the three call buttons' text together (down to 8sp) until the longest word of any
     * of them fits its button, so a long label wraps between words and never in the middle of one.
     */
    private fun fitCallButtons() {
        val buttons = listOf(btnSpeaker, btnMute, btnKeypad)
        if (buttons.any { it.width <= 0 }) return
        val paint = android.graphics.Paint()
        var size = Float.MAX_VALUE
        for (btn in buttons) {
            val base = baseTextPx.getOrPut(btn) { btn.textSize }
            val floor = minOf(base, TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 8f, resources.displayMetrics))
            val room = btn.width - btn.paddingLeft - btn.paddingRight - 2 * resources.displayMetrics.density * 4
            val words = btn.text.toString().split(' ', '\n').filter { it.isNotEmpty() }
            paint.set(btn.paint)
            var s = base
            while (s > floor) {
                paint.textSize = s
                if (words.all { paint.measureText(it) <= room }) break
                s -= 1f
            }
            size = minOf(size, s)
        }
        for (btn in buttons) if (btn.textSize != size) btn.setTextSize(TypedValue.COMPLEX_UNIT_PX, size)
    }

    private fun fitWordsOnLayout(btn: TextView) {
        btn.addOnLayoutChangeListener { _, l, _, r, _, ol, _, or, _ -> if (r - l != or - ol) fitCallButtons() }
    }

    private fun setupDialpads() {
        val keys = listOf(
            "1" to "",
            "2" to "ABC",
            "3" to "DEF",
            "4" to "GHI",
            "5" to "JKL",
            "6" to "MNO",
            "7" to "PQRS",
            "8" to "TUV",
            "9" to "WXYZ",
            "*" to "",
            "0" to "+",
            "#" to "",
        )
        dialGrid.removeAllViews()
        inCallDtmfGrid.removeAllViews()
        for ((digit, sub) in keys) {
            val dialBtn = makeKeyButton(digit, sub, onTap = {
                dialInput.append(digit)
            }, onLongZero = if (digit == "0") {
                { dialInput.append("+") }
            } else {
                null
            })
            dialGrid.addView(dialBtn)
            inCallDtmfGrid.addView(makeKeyButton(digit, sub, onTap = {
                SilentInCallService.sendDtmfBurst(digit[0])
            }))
        }
        populateSimChips()
    }

    private fun makeKeyButton(
        digit: String,
        sub: String,
        onTap: () -> Unit,
        onLongZero: (() -> Unit)? = null,
    ): Button = Button(this).apply {
        isAllCaps = false
        stateListAnimator = null
        setBackgroundResource(R.drawable.bg_dial_key)
        gravity = Gravity.CENTER
        val ssb = SpannableStringBuilder(digit)
        if (sub.isNotEmpty()) {
            ssb.append("\n").append(sub)
            val start = digit.length + 1
            ssb.setSpan(RelativeSizeSpan(0.42f), start, ssb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            ssb.setSpan(
                ForegroundColorSpan(getColor(R.color.bg_muted)),
                start,
                ssb.length,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
        }
        text = ssb
        setTextSize(TypedValue.COMPLEX_UNIT_DIP, if (isLandscape()) 18f else 22f)
        setTextColor(getColor(R.color.bg_text))
        setLineSpacing(0f, 0.85f)
        layoutParams = GridLayout.LayoutParams().apply {
            width = 0
            height = dp(if (isLandscape()) 48 else 58)
            columnSpec = GridLayout.spec(GridLayout.UNDEFINED, 1f)
            val m = dp(if (isLandscape()) 3 else 5)
            setMargins(m, m, m, m)
        }
        setOnClickListener { v ->
            tapHaptic(v)
            onTap()
        }
        if (onLongZero != null) {
            setOnLongClickListener { v ->
                v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                onLongZero()
                true
            }
        }
    }

    private fun populateSimChips() {
        dialSimContainer.removeAllViews()
        val sims = SimList.read(this)
        if (sims == null || sims.length() <= 1) {
            dialSimContainer.visibility = View.GONE
            if (sims != null && sims.length() == 1) {
                selectedSubId = sims.optJSONObject(0)?.optInt("sub_id")?.takeIf { it >= 0 }
            }
            return
        }
        dialSimContainer.visibility = View.VISIBLE
        if (selectedSubId == null) {
            selectedSubId = sims.optJSONObject(0)?.optInt("sub_id")?.takeIf { it >= 0 }
        }
        for (i in 0 until sims.length()) {
            val s = sims.optJSONObject(i) ?: continue
            val sub = s.optInt("sub_id", -1).takeIf { it >= 0 } ?: continue
            val label = s.optString("label").ifBlank { "SIM ${i + 1}" }
            val active = sub == selectedSubId
            val btn = Button(this).apply {
                isAllCaps = false
                stateListAnimator = null
                text = label
                textSize = 13f
                setPadding(dp(14), dp(6), dp(14), dp(6))
                setBackgroundResource(if (active) R.drawable.bg_btn_active else R.drawable.bg_btn_secondary)
                setTextColor(getColor(if (active) R.color.bg_on_accent else R.color.bg_on_secondary))
                layoutParams = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    dp(48),
                ).apply {
                    if (i > 0) marginStart = dp(8)
                }
                setOnClickListener { v ->
                    tapHaptic(v)
                    selectedSubId = sub
                    populateSimChips()
                }
            }
            dialSimContainer.addView(btn)
        }
    }

    private fun placeManualCall() {
        val raw = dialInput.text.toString().trim()
        if (raw.isEmpty()) {
            Toast.makeText(this, R.string.sa_dial_empty, Toast.LENGTH_SHORT).show()
            return
        }
        if (!Prefs.isAiCallEnabled(this)) {
            if (PhoneModeManager.openSystemPhoneApp(this, raw)) {
                finish()
                return
            }
        }
        try {
            val tm = getSystemService(TelecomManager::class.java)
            val uri = Uri.fromParts("tel", raw, null)
            val extras = Bundle()
            selectedSubId?.let { sub ->
                findAccountForSub(tm, sub)?.let { handle ->
                    extras.putParcelable(TelecomManager.EXTRA_PHONE_ACCOUNT_HANDLE, handle)
                }
            }
            tm?.placeCall(uri, extras)
            callerId = raw
            callerName = ""
            currentMode = MODE_IN_CALL
            renderMode()
        } catch (e: SecurityException) {
            Toast.makeText(this, e.message ?: "Permission required", Toast.LENGTH_LONG).show()
        } catch (e: Exception) {
            Toast.makeText(this, e.message ?: "Dial failed", Toast.LENGTH_LONG).show()
        }
    }

    private fun findAccountForSub(tm: TelecomManager?, subId: Int): PhoneAccountHandle? {
        if (tm == null) return null
        val tel = getSystemService(android.telephony.TelephonyManager::class.java) ?: return null
        val accounts = try {
            tm.callCapablePhoneAccounts
        } catch (_: SecurityException) {
            return null
        }
        return accounts.firstOrNull { handle ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                try {
                    tel.getSubscriptionId(handle) == subId
                } catch (_: Exception) {
                    false
                }
            } else {
                false
            }
        }
    }

    private fun avatarGlyph(name: String, number: String): String {
        val cleanName = name.trim()
        if (cleanName.isNotEmpty()) {
            return cleanName.codePoints().findFirst().orElse('?'.code).let { String(Character.toChars(it)).uppercase() }
        }
        val cleanNum = number.trim().trimStart('+')
        if (cleanNum.isNotEmpty()) {
            return cleanNum.takeLast(2)
        }
        return "•"
    }

    private fun renderMode() {
        val ringing = currentMode == MODE_INCOMING_WL || currentMode == MODE_INCOMING
        incomingWhitelistPanel.visibility = if (ringing) View.VISIBLE else View.GONE
        urgentPromptPanel.visibility = if (currentMode == MODE_URGENT) View.VISIBLE else View.GONE
        inCallPanel.visibility = if (currentMode == MODE_IN_CALL) View.VISIBLE else View.GONE
        dialerPanel.visibility = if (currentMode == MODE_DIALER) View.VISIBLE else View.GONE
        dialGrid.visibility = if (currentMode == MODE_DIALER) View.VISIBLE else View.GONE
        reasonCard.visibility = if (currentMode == MODE_URGENT && reason.isNotBlank()) View.VISIBLE else View.GONE
        reasonText.text = reason

        val isUrgent = currentMode == MODE_URGENT
        badgeText.setBackgroundResource(if (isUrgent) R.drawable.bg_badge_warn else R.drawable.bg_badge_accent)
        badgeText.setTextColor(getColor(if (isUrgent) R.color.bg_warn else R.color.bg_on_accent_soft))

        val displayTitle = callerName.ifBlank { callerId }.ifBlank { getString(R.string.sa_call_unknown) }
        when (currentMode) {
            MODE_INCOMING_WL, MODE_INCOMING -> {
                avatarWrap.visibility = View.VISIBLE
                avatarText.text = avatarGlyph(callerName, callerId)
                // A call that rings for the owner (the AI could not take it, or a normal
                // phone) rings here the same way, without "hand to AI".
                val aiUnavailable = currentMode == MODE_INCOMING_WL && CallScreenRules.isAiUnavailable(reason)
                badgeText.text = getString(
                    when {
                        aiMissed -> R.string.sa_ai_missed_title
                        aiUnavailable -> R.string.owner_ring_ai_unavailable
                        currentMode == MODE_INCOMING -> R.string.sa_incoming_title
                        else -> R.string.sa_badge_whitelist
                    },
                )
                val handAi = currentMode == MODE_INCOMING_WL && !aiMissed && !aiUnavailable
                findViewById<Button>(R.id.ocBtnWlHandAi).visibility = if (handAi) View.VISIBLE else View.GONE
                titleText.text = displayTitle
                subtitleText.text = callerId.takeIf { callerName.isNotBlank() }.orEmpty()
            }
            MODE_URGENT -> {
                avatarWrap.visibility = View.VISIBLE
                avatarText.text = avatarGlyph(callerName, callerId)
                badgeText.text = getString(R.string.sa_badge_urgent)
                titleText.text = displayTitle
                subtitleText.text = callerId.takeIf { callerName.isNotBlank() }.orEmpty()
            }
            MODE_IN_CALL -> {
                avatarWrap.visibility = View.VISIBLE
                avatarText.text = avatarGlyph(callerName, callerId)
                badgeText.text = getString(R.string.sa_badge_in_call)
                titleText.text = displayTitle
                inCallDtmfGrid.visibility = if (showDtmfPad) View.VISIBLE else View.GONE
                styleToggleButton(btnKeypad, showDtmfPad)
            }
            MODE_DIALER -> {
                avatarWrap.visibility = View.GONE
                badgeText.text = getString(R.string.sa_badge_dialer)
                titleText.text = getString(R.string.sa_dialer_title)
                subtitleText.text = ""
            }
        }
        if (currentMode != MODE_IN_CALL) inCallDtmfGrid.visibility = View.GONE
        // Landscape with large text: the avatar goes, so the name and the buttons keep the room.
        if (isLandscape() && resources.configuration.fontScale > 1.15f) avatarWrap.visibility = View.GONE
        placeActions()
        updateLiveState()
    }

    /**
     * Landscape: with a keypad on screen the buttons sit under the caller (left) and the keypad
     * is on the right; without one the caller stays left and the buttons move to the right
     * column, so the screen is two columns and no button runs across it.
     */
    private fun placeActions() {
        val actions = findViewById<ViewGroup?>(R.id.ocActions) ?: return
        val left = findViewById<ViewGroup>(R.id.ocLeftCol)
        val right = findViewById<ViewGroup>(R.id.ocRightCol)
        val keypad = dialGrid.visibility == View.VISIBLE || inCallDtmfGrid.visibility == View.VISIBLE
        val target = if (keypad) left else right
        right.visibility = if (keypad) View.GONE else View.VISIBLE
        if (actions.parent !== target) {
            (actions.parent as? ViewGroup)?.removeView(actions)
            target.addView(actions)
        }
    }

    private fun updateLiveState() {
        if (previewOnly) {
            if (SystemClock.elapsedRealtime() >= previewDeadlineElapsedMs) {
                finish()
                return
            }
            if (!CallAudioService.isAnyCallBusy() && !OwnerRing.isHandedToOwner()) {
                if (com.pixelcallai.streamer.live.NotifyPolicy.isPhoneCallBusy(this)) finish()
                return
            }
            previewOnly = false
            previewDeadlineElapsedMs = 0L
            handler.removeCallbacks(previewCloseRunnable)
            if (!OwnerRing.isHandedToOwner() && SilentInCallService.ownerCallLookup(0L).second == null) {
                finish()
                return
            }
        }
        if (currentMode == MODE_DIALER) {
            paintVerdict()
            return
        }
        val (seen, snap) = SilentInCallService.ownerCallLookup(shownCall)
        // This screen's own call ended: close. Not seeing it for a moment (the in-call
        // service not bound yet) changes nothing.
        if (CallScreenRules.shouldClose(seen, snap?.state)) {
            finish()
            return
        }
        if (snap == null) return
        if (shownCall == 0L && snap.instanceId != 0L) {
            // From now on this screen is about this call only.
            shownCall = snap.instanceId
            if (resumed) OwnerRing.setCallScreenShowing(shownCall)
        }
        val ringing = currentMode == MODE_INCOMING || currentMode == MODE_INCOMING_WL
        if (ringing && answerSentAt != 0L) {
            when (CallScreenRules.answerWait(answerSentAt, SystemClock.uptimeMillis(), snap.state)) {
                CallScreenRules.AnswerWait.CONNECTED -> {
                    answerSentAt = 0L
                    currentMode = MODE_IN_CALL
                    renderMode()
                    return
                }
                CallScreenRules.AnswerWait.FAILED -> {
                    answerSentAt = 0L
                    findViewById<Button>(R.id.ocBtnWlAnswer).isEnabled = true
                    Toast.makeText(this, R.string.owner_answer_failed, Toast.LENGTH_LONG).show()
                }
                CallScreenRules.AnswerWait.WAITING -> {}
            }
            return
        }
        if (ringing && snap.state == Call.STATE_ACTIVE) {
            if (currentMode == MODE_INCOMING_WL && !CallAudioService.isOwnerHandlingCall()) {
                // The AI answered it: nothing for the owner here.
                finish()
                return
            }
            // Answered elsewhere (a headset button): show the call controls.
            currentMode = MODE_IN_CALL
            renderMode()
            return
        }
        if (currentMode == MODE_IN_CALL) {
            if (snap.number.isNotBlank() && callerName.isBlank()) {
                titleText.text = snap.number
                avatarText.text = avatarGlyph("", snap.number)
            }
            subtitleText.text = when (snap.state) {
                Call.STATE_DIALING, Call.STATE_CONNECTING -> getString(R.string.sa_state_dialing)
                Call.STATE_ACTIVE -> formatDuration(snap.connectTimeMs)
                Call.STATE_HOLDING -> getString(R.string.sa_state_holding)
                else -> ""
            }
            btnSpeaker.text = getString(
                if (snap.speakerOn) R.string.sa_btn_speaker_on else R.string.sa_btn_speaker_off,
            )
            styleToggleButton(btnSpeaker, snap.speakerOn)
            btnMute.text = getString(
                if (snap.micMuted) R.string.sa_btn_unmute else R.string.sa_btn_mute,
            )
            styleToggleButton(btnMute, snap.micMuted)
        }
        paintVerdict()
    }

    /** The record of the call Bageo is on now; the label shows for that call only. */
    private fun liveRecordId(): String? = com.pixelcallai.streamer.live.LiveCallHub.state()?.recordId

    /** A short label above the controls. Closing it does not block the buttons or the keypad. */
    private fun paintVerdict() {
        val snap = if (currentMode == MODE_DIALER) null else VerdictBanner.visible(liveRecordId())
        if (snap == null) {
            verdictRow.visibility = View.GONE
            return
        }
        val scam = snap.tag == VerdictBanner.SCAM
        verdictText.text = VerdictBanner.words(this, snap.tag)
        val ink = getColor(if (scam) R.color.bg_bad else R.color.bg_warn)
        val fill = getColor(if (scam) R.color.bg_bad_soft else R.color.bg_warn_soft)
        verdictText.setTextColor(ink)
        findViewById<Button>(R.id.ocVerdictClose).setTextColor(ink)
        verdictRow.background = GradientDrawable().apply {
            cornerRadius = dp(12).toFloat()
            setColor(fill)
        }
        verdictRow.visibility = View.VISIBLE
    }

    private fun formatDuration(connectTimeMs: Long): String {
        if (connectTimeMs <= 0L) return getString(R.string.sa_state_connected)
        val elapsedSec = ((System.currentTimeMillis() - connectTimeMs) / 1000L).coerceAtLeast(0L)
        val mins = elapsedSec / 60L
        val secs = elapsedSec % 60L
        return String.format("%02d:%02d", mins, secs)
    }

    private fun isLandscape(): Boolean =
        resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density + 0.5f).toInt()

    companion object {
        private const val STATE_MODE = "oc_mode"
        private const val STATE_CALLER_ID = "oc_caller_id"
        private const val STATE_CALLER_NAME = "oc_caller_name"
        private const val STATE_DTMF = "oc_dtmf"
        private const val STATE_CALL = "oc_call"
        private const val STATE_ANSWER_AT = "oc_answer_at"
        private const val STATE_SUB = "oc_sub"
        private const val STATE_PREVIEW_ONLY = "oc_preview_only"
        private const val STATE_PREVIEW_DEADLINE = "oc_preview_deadline"
        const val EXTRA_PREVIEW_ONLY = "bageo_preview_only"
        const val MODE_INCOMING_WL = "incoming_whitelist"
        const val MODE_INCOMING = OwnerRing.SCREEN_INCOMING
        const val MODE_URGENT = "urgent_prompt"
        const val MODE_IN_CALL = "in_call"
        const val MODE_DIALER = "dialer"
    }
}
