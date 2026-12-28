// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.Context
import android.content.SharedPreferences
import android.util.Log
import java.io.File
import java.net.URI
import org.json.JSONArray

object Prefs {
    private const val TAG = "Prefs"
    private const val NAME = "pixel_call_ai"
    private const val KEY_APP_THEME_MODE = "app_theme_mode"
    private const val KEY_APP_LANGUAGE = "app_language"
    const val KEY_MODE = "AUDIO_MODE"
    const val KEY_LAST_CALLER_ID = "LAST_CALLER_ID"
    const val KEY_LAST_SIM_COUNTRY = "LAST_SIM_COUNTRY"
    const val KEY_LAST_SIM_SUB_ID = "LAST_SIM_SUB_ID"
    const val KEY_AGENT_URL = "AGENT_URL"
    /**
     * Wi-Fi addresses the agent sent over USB (`agent_info`), as a JSON array. They carry
     * the pairing password, so they stay in this private storage and out of every log.
     */
    const val KEY_WIFI_URLS = "WIFI_URLS"
    /**
     * The address paired by IP address ([IpPairing]), with the pairing key. Kept apart from
     * [KEY_WIFI_URLS]: a Bageo in Docker sends no Wi-Fi addresses, and that must not clear it.
     */
    const val KEY_IP_URL = "IP_PAIRED_URL"
    /**
     * The link key Bageo handed over USB ([PhoneLinkAuth]). Once there, every connection
     * must pass the link check; only "Forget Wi-Fi connection" clears it. Never logged.
     */
    private const val KEY_LINK_KEY = "PHONE_LINK_KEY"
    /** Web console address the agent sent (`agent_info`); cleared on every new connection. */
    const val KEY_CONSOLE_URL = "CONSOLE_URL"
    /** Version of the connected Bageo agent (`agent_info`); cleared on every new connection. */
    const val KEY_AGENT_VERSION = "AGENT_VERSION"
    /** Id of the last mode switch whose `set_mode_result` went to the agent. */
    const val KEY_REPORTED_APPLY_ID = "REPORTED_APPLY_ID"
    /**
     * The switch of app versions before 0.2.2 ("AI answering", default on). It is not
     * used any more; when an upgraded phone still has it off, the setup screen says that
     * the phone now answers with the AI until the new switch is turned off.
     */
    private const val KEY_LEGACY_AI_CALL_ENABLED = "AI_CALL_ENABLED"
    /**
     * Legacy agent-synced spam blocklist key. Reject gating is **disabled**;
     * [setBlocklist] may still store unused values from `blocklist_sync`.
     */
    const val KEY_BLOCKLIST = "SPAM_BLOCKLIST"
    const val MODE_SILENT_LOCAL = "SILENT_LOCAL"

    /** The AI answers every call (the module's takeover). */
    const val PHONE_MODE_AI = "ai"
    /** An ordinary phone: calls ring and the owner answers them. */
    const val PHONE_MODE_NORMAL = "normal"

    /**
     * Mirror of the module's `/data/adb/pixelcallai/mode` (see [PhoneModeManager]).
     * A plain file, not SharedPreferences: the `:screening` process reads it too, and
     * SharedPreferences would serve it a stale cached copy.
     */
    private const val PHONE_MODE_FILE = "phone_mode"

    /**
     * Characters dropped before the mode is compared, the same as service.sh and the
     * root script: blanks (space, tab, CR, LF, VT, FF) and a UTF-8 byte order mark.
     */
    private const val MODE_JUNK = " \t\r\n\u000B\u000C\uFEFF"

    /**
     * This process's copy of the mode, so the call path does not read a file every
     * 500 ms. Set by [setPhoneMode] (the main process makes every switch); the
     * `:screening` process reloads it with [refreshPhoneMode] once per call.
     */
    @Volatile
    private var cachedPhoneMode: String? = null

    /**
     * Device-protected prefs so BootReceiver / direct-boot arming works before the
     * lockscreen is dismissed (a dedicated phone usually sits locked on a USB cable).
     */
    private fun sp(ctx: Context): SharedPreferences {
        val de = ctx.createDeviceProtectedStorageContext()
        return de.getSharedPreferences(NAME, Context.MODE_PRIVATE)
    }

    private fun phoneModeFile(ctx: Context): File =
        File(ctx.createDeviceProtectedStorageContext().filesDir, PHONE_MODE_FILE)

    /**
     * [PHONE_MODE_AI] unless the phone was switched to a normal phone. No file = AI,
     * which is how every phone ran before the switch existed. (The old
     * `AI_CALL_ENABLED` preference does not change it; see [legacyAiSwitchOff].)
     */
    fun phoneMode(ctx: Context): String = cachedPhoneMode ?: refreshPhoneMode(ctx)

    /** Read the mode file again (the `:screening` process, once per incoming call). */
    fun refreshPhoneMode(ctx: Context): String {
        val text = try {
            val f = phoneModeFile(ctx)
            if (f.isFile) f.readText() else ""
        } catch (_: Exception) {
            ""
        }
        return normalizeMode(text).also { cachedPhoneMode = it }
    }

    /**
     * The app's copy of the mode read fresh, for the call screener: no file is AI (as
     * [phoneMode]), but a file that is there and cannot be read is null, not AI.
     */
    fun readPhoneModeOrNull(ctx: Context): String? = try {
        val f = phoneModeFile(ctx)
        if (f.isFile) normalizeMode(f.readText()).also { cachedPhoneMode = it } else PHONE_MODE_AI
    } catch (_: Exception) {
        null
    }

    /** "normal" after dropping blanks and a BOM; anything else is AI. */
    fun normalizeMode(raw: String): String =
        if (raw.filterNot { it in MODE_JUNK } == PHONE_MODE_NORMAL) PHONE_MODE_NORMAL else PHONE_MODE_AI

    fun hasPhoneModeFile(ctx: Context): Boolean = try {
        phoneModeFile(ctx).isFile
    } catch (_: Exception) {
        false
    }

    /** Only [PhoneModeManager] calls this, after the module's file says the same. */
    fun setPhoneMode(ctx: Context, mode: String): Boolean {
        val file = phoneModeFile(ctx)
        return try {
            file.parentFile?.mkdirs()
            val tmp = File(file.parentFile, "$PHONE_MODE_FILE.tmp")
            tmp.writeText(mode)
            if (!tmp.renameTo(file)) file.writeText(mode)
            refreshPhoneMode(ctx) == mode
        } catch (_: Exception) {
            false
        }
    }

    /** True in AI mode: the app answers calls, mutes the phone and holds the phone-app roles. */
    fun isAiCallEnabled(ctx: Context): Boolean = phoneMode(ctx) == PHONE_MODE_AI

    /** The old "AI answering" switch was off on this phone (before the upgrade). */
    fun legacyAiSwitchOff(ctx: Context): Boolean =
        !sp(ctx).getBoolean(KEY_LEGACY_AI_CALL_ENABLED, true)

    /** After the first switch with the new control the old setting means nothing. */
    fun clearLegacyAiSwitch(ctx: Context) {
        sp(ctx).edit().remove(KEY_LEGACY_AI_CALL_ENABLED).apply()
    }

    fun reportedApplyId(ctx: Context): String =
        sp(ctx).getString(KEY_REPORTED_APPLY_ID, "").orEmpty()

    fun setReportedApplyId(ctx: Context, id: String) {
        sp(ctx).edit().putString(KEY_REPORTED_APPLY_ID, id).apply()
    }

    /** The link key Bageo handed over USB, or null (bridge flavor only). */
    fun linkKey(ctx: Context): String? =
        PhoneLinkAuth.normalizeKey(sp(ctx).getString(KEY_LINK_KEY, null))

    /** Stores a valid key; returns true when it changed. Written at once (a call may follow). */
    fun setLinkKey(ctx: Context, raw: String?): Boolean {
        val key = PhoneLinkAuth.normalizeKey(raw) ?: return false
        if (key == linkKey(ctx)) return false
        return sp(ctx).edit().putString(KEY_LINK_KEY, key).commit()
    }

    /** The web console's address, when the connected agent sent one. */
    fun consoleUrl(ctx: Context): String? =
        sp(ctx).getString(KEY_CONSOLE_URL, null)?.trim()?.takeIf { isWebUrl(it) }

    /**
     * Blank, not an http(s) address, or not on the local network removes it (the button
     * is hidden): a Bageo answer must not send the owner's browser somewhere else.
     */
    fun setConsoleUrl(ctx: Context, url: String?) {
        val cleaned = url?.trim().orEmpty()
        val editor = sp(ctx).edit()
        if (isWebUrl(cleaned) && PhoneLinkAuth.isAcceptableConsoleUrl(cleaned)) {
            editor.putString(KEY_CONSOLE_URL, cleaned)
        } else {
            editor.remove(KEY_CONSOLE_URL)
        }
        editor.apply()
    }

    /** Version of the connected Bageo agent, when the agent sent one. */
    fun agentVersion(ctx: Context): String? =
        sp(ctx).getString(KEY_AGENT_VERSION, null)?.trim()?.takeIf { it.isNotEmpty() }

    /** Blank removes it (the version mismatch hint is hidden). */
    fun setAgentVersion(ctx: Context, version: String?) {
        val cleaned = version?.trim().orEmpty()
        val editor = sp(ctx).edit()
        if (cleaned.isNotEmpty()) editor.putString(KEY_AGENT_VERSION, cleaned) else editor.remove(KEY_AGENT_VERSION)
        editor.apply()
    }

    fun isWebUrl(url: String): Boolean {
        val u = url.trim()
        if (!u.startsWith("http://") && !u.startsWith("https://")) return false
        return try {
            !URI(u).host.isNullOrBlank()
        } catch (_: Exception) {
            false
        }
    }

    /**
     * WebSocket URL of the agent. Default [BuildConfig.BRIDGE_WS_URL]
     * (`ws://127.0.0.1:8765`, reached through `adb reverse` over USB). A stored value
     * that is not a valid `ws://` / `wss://` URL is ignored, so a bad setting can
     * never break the call path.
     */
    fun agentUrl(ctx: Context): String {
        val stored = sp(ctx).getString(KEY_AGENT_URL, null)?.trim()
        return if (stored != null && isValidAgentUrl(stored)) stored else BuildConfig.BRIDGE_WS_URL
    }

    /** Blank, invalid or default value clears the override (back to the USB default). */
    fun setAgentUrl(ctx: Context, url: String?) {
        val cleaned = url?.trim().orEmpty()
        val editor = sp(ctx).edit()
        if (cleaned == BuildConfig.BRIDGE_WS_URL || !isValidAgentUrl(cleaned)) {
            editor.remove(KEY_AGENT_URL)
        } else {
            editor.putString(KEY_AGENT_URL, cleaned)
        }
        editor.apply()
    }

    /** Must start with `ws://` or `wss://` and parse to a URI with a host. */
    fun isValidAgentUrl(url: String): Boolean {
        val u = url.trim()
        if (!u.startsWith("ws://") && !u.startsWith("wss://")) return false
        return try {
            !URI(u).host.isNullOrBlank()
        } catch (_: Exception) {
            false
        }
    }

    /** For logs: drop the query string, which may carry an access token. */
    fun redactUrl(url: String): String = url.substringBefore('?')

    /** True when the user typed their own address under Advanced (it replaces USB and Wi-Fi). */
    fun isManualAgentUrl(ctx: Context): Boolean = agentUrl(ctx) != BuildConfig.BRIDGE_WS_URL

    /**
     * The Wi-Fi addresses the agent gave this phone; empty when not paired. Only pinned
     * `wss://` ones count: a list from an older version with none of them is forgotten
     * (the phone is plugged in once more to get new ones).
     */
    fun wifiUrls(ctx: Context): List<String> {
        val raw = sp(ctx).getString(KEY_WIFI_URLS, null) ?: return emptyList()
        return try {
            val arr = JSONArray(raw)
            val urls = (0 until arr.length()).map { arr.optString(it) }.filter { isValidAgentUrl(it) }
            val kept = PhoneLinkAuth.pinnedOnly(urls).distinct().take(ConnectionPlan.MAX_WIFI_URLS)
            if (kept.isEmpty() && urls.isNotEmpty()) {
                sp(ctx).edit().remove(KEY_WIFI_URLS).apply()
                Log.w(TAG, "stored Wi-Fi addresses were unencrypted: forgotten; plug the phone in once to pair again")
            }
            kept
        } catch (_: Exception) {
            emptyList()
        }
    }

    /** Only valid `ws://` / `wss://` addresses are kept; an empty list forgets Wi-Fi. */
    fun setWifiUrls(ctx: Context, urls: List<String>) {
        val clean = urls.map { it.trim() }.filter { isValidAgentUrl(it) }.distinct()
            .take(ConnectionPlan.MAX_WIFI_URLS)
        val editor = sp(ctx).edit()
        if (clean.isEmpty()) editor.remove(KEY_WIFI_URLS) else editor.putString(KEY_WIFI_URLS, JSONArray(clean).toString())
        editor.apply()
    }

    fun clearWifiUrls(ctx: Context) = setWifiUrls(ctx, emptyList())

    /**
     * The address paired by IP address, when there is one. Only a pinned `wss://` one
     * counts: a plain `ws://` pairing from an older version is forgotten (pair again).
     */
    fun ipUrl(ctx: Context): String? {
        val stored = sp(ctx).getString(KEY_IP_URL, null)?.trim() ?: return null
        if (isValidAgentUrl(stored) && PhoneLinkAuth.isPinned(stored)) return stored
        sp(ctx).edit().remove(KEY_IP_URL).apply()
        Log.w(TAG, "the IP pairing was unencrypted: forgotten; pair by IP address again")
        return null
    }

    /**
     * Null or an invalid address forgets it. A fresh pairing also keeps the link key that
     * came with it ([IpPairing.takeLinkKey]), replacing one from another Bageo, or clears
     * it when that Bageo sent none.
     */
    fun setIpUrl(ctx: Context, url: String?) {
        val cleaned = url?.trim().orEmpty()
        val editor = sp(ctx).edit()
        if (isValidAgentUrl(cleaned)) {
            editor.putString(KEY_IP_URL, cleaned)
            when (val key = IpPairing.takeLinkKey(cleaned)) {
                null -> {}
                "" -> editor.remove(KEY_LINK_KEY)
                else -> editor.putString(KEY_LINK_KEY, key)
            }
        } else {
            editor.remove(KEY_IP_URL)
        }
        editor.commit()
    }

    /** The phone can reach Bageo without the cable: Wi-Fi addresses from USB, or pairing by IP. */
    fun hasNetworkPairing(ctx: Context): Boolean = wifiUrls(ctx).isNotEmpty() || ipUrl(ctx) != null

    /**
     * "Forget Wi-Fi connection": both kinds, and the link key (the next USB connection
     * hands it over again).
     */
    fun forgetNetworkPairing(ctx: Context) {
        clearWifiUrls(ctx)
        setIpUrl(ctx, null)
        sp(ctx).edit().remove(KEY_LINK_KEY).apply()
    }

    /**
     * Handles the `wifi` part of `agent_info`: [incoming] null = the field was missing, keep
     * what is stored; an empty list clears it. Only `wss://` addresses with a certificate
     * pin on the local network are kept ([PhoneLinkAuth.isAcceptableWifiUrl]).
     */
    fun applyAgentWifi(ctx: Context, incoming: List<String>?) {
        if (incoming == null) return
        setWifiUrls(
            ctx,
            ConnectionPlan.nextWifiUrls(wifiUrls(ctx), incoming) {
                isValidAgentUrl(it) && PhoneLinkAuth.isAcceptableWifiUrl(it)
            },
        )
    }

    /** The addresses to try, in order (see [ConnectionPlan.candidates]). */
    fun connectionCandidates(ctx: Context): List<String> =
        if (BuildConfig.STANDALONE) {
            listOf(BuildConfig.BRIDGE_WS_URL)
        } else {
            ConnectionPlan.candidates(
                BuildConfig.BRIDGE_WS_URL,
                agentUrl(ctx),
                ConnectionPlan.networkUrls(ipUrl(ctx), wifiUrls(ctx)),
            )
        }

    fun audioMode(ctx: Context): String =
        sp(ctx).getString(KEY_MODE, MODE_SILENT_LOCAL) ?: MODE_SILENT_LOCAL

    /** Incoming caller id from screening / InCall / PHONE_STATE (not the phone's own MSISDN). */
    fun lastCallerId(ctx: Context): String =
        sp(ctx).getString(KEY_LAST_CALLER_ID, "") ?: ""

    fun setLastCallerId(ctx: Context, callerId: String) {
        val cleaned = callerId.trim()
        if (cleaned.isEmpty()) return
        sp(ctx).edit().putString(KEY_LAST_CALLER_ID, cleaned).apply()
    }

    fun clearLastCallerId(ctx: Context) {
        sp(ctx).edit().remove(KEY_LAST_CALLER_ID).apply()
    }

    /**
     * Country of the SIM the current call came in on (ISO 3166 alpha-2, lowercase;
     * "" = unknown). The agent waits for a carrier's international-call warning only
     * on SIMs whose carrier plays one.
     */
    fun lastSimCountry(ctx: Context): String =
        sp(ctx).getString(KEY_LAST_SIM_COUNTRY, "") ?: ""

    fun setLastSimCountry(ctx: Context, iso: String) {
        sp(ctx).edit().putString(KEY_LAST_SIM_COUNTRY, iso.trim().lowercase()).apply()
    }

    /** Subscription id of the SIM the current call uses; null = unknown. */
    fun lastSimSubId(ctx: Context): Int? =
        sp(ctx).getInt(KEY_LAST_SIM_SUB_ID, NO_SUB_ID).takeIf { it >= 0 }

    fun setLastSimSubId(ctx: Context, subId: Int?) {
        val editor = sp(ctx).edit()
        if (subId == null || subId < 0) editor.remove(KEY_LAST_SIM_SUB_ID) else editor.putInt(KEY_LAST_SIM_SUB_ID, subId)
        editor.apply()
    }

    /**
     * A new call starts: forget the previous call's number and SIM, so a hidden number
     * can never show up as the last caller.
     */
    fun clearLastCallInfo(ctx: Context) {
        sp(ctx).edit()
            .remove(KEY_LAST_CALLER_ID)
            .putString(KEY_LAST_SIM_COUNTRY, "")
            .remove(KEY_LAST_SIM_SUB_ID)
            .apply()
    }

    fun blocklist(ctx: Context): Set<String> =
        sp(ctx).getStringSet(KEY_BLOCKLIST, emptySet()) ?: emptySet()

    /** Stored but unused — blocklist reject is disabled; screening never consults this. */
    fun setBlocklist(ctx: Context, numbers: Collection<String>) {
        val cleaned = numbers.map { it.trim() }.filter { it.isNotEmpty() }.toSet()
        sp(ctx).edit().putStringSet(KEY_BLOCKLIST, cleaned).apply()
    }

    /** Always false — spam blocklist / pre-answer reject is disabled. */
    @Suppress("UNUSED_PARAMETER")
    fun isBlocklisted(ctx: Context, caller: String): Boolean = false

    /** Kept for the prefs contract / historical normalization (spaces + dashes). */
    @Suppress("unused")
    private fun normalizeNumber(s: String): String =
        s.filter { !it.isWhitespace() && it != '-' }

    private const val KEY_STANDALONE_DAILY_SOUND = "STANDALONE_DAILY_SOUND"
    private const val KEY_STANDALONE_PERSISTENT_NOTIF = "STANDALONE_PERSISTENT_NOTIF"
    private const val KEY_STANDALONE_CALL_SUMMARY_NOTIF = "STANDALONE_CALL_SUMMARY_NOTIF"
    private const val KEY_STANDALONE_WHITELIST_ACTION = "STANDALONE_WHITELIST_ACTION"
    private const val KEY_STANDALONE_DND_AUTO_AI = "STANDALONE_DND_AUTO_AI"
    private const val KEY_STANDALONE_DND_ANY_MODE = "STANDALONE_DND_ANY_MODE"
    private const val KEY_STANDALONE_DND_RULE_ID = "STANDALONE_DND_RULE_ID"
    private const val KEY_STANDALONE_DND_RULE_VERSION = "STANDALONE_DND_RULE_VERSION"
    private const val KEY_STANDALONE_DND_RULE_MIRRORS = "STANDALONE_DND_RULE_MIRRORS"
    private const val KEY_STANDALONE_DND_RULE_DISMISSED = "STANDALONE_DND_RULE_DISMISSED"
    private const val KEY_STANDALONE_LAST_DND_ACTIVE = "STANDALONE_LAST_DND_ACTIVE"
    private const val KEY_STANDALONE_MANUAL_MODE_AT = "STANDALONE_MANUAL_MODE_AT"
    private const val KEY_STANDALONE_DND_AI_AT = "STANDALONE_DND_AI_AT"

    const val WHITELIST_ACTION_URGENT_PROMPT = "urgent_prompt"
    const val WHITELIST_ACTION_RING_PHONE = "ring_phone"
    const val WHITELIST_ACTION_FORWARD_NUMBER = "forward_number"
    const val WHITELIST_ACTION_AI_ONLY = "ai_only"

    /** Standalone edition: keep daily notification/media sounds intact while AI handles calls (default true). */
    fun isStandaloneDailySound(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_DAILY_SOUND, true)

    fun setStandaloneDailySound(ctx: Context, enabled: Boolean) {
        sp(ctx).edit().putBoolean(KEY_STANDALONE_DAILY_SOUND, enabled).apply()
        if (enabled) PhoneModeManager.onDailySoundEnabled(ctx) else PhoneModeManager.onDailySoundDisabled(ctx)
    }

    private const val KEY_SILENCE_RELEASE_PENDING = "SILENCE_RELEASE_PENDING"
    private const val KEY_OWNER_RINGER_BEFORE_AI = "OWNER_RINGER_BEFORE_AI"
    private const val KEY_OWNER_DND_ALLOWS_BEFORE_AI = "OWNER_DND_ALLOWS_BEFORE_AI"

    /**
     * The owner turned "Do Not Disturb while AI answers" off, but the module's Do Not
     * Disturb has not been released yet (a call was up, or a switch had not finished).
     */
    fun isSilenceReleasePending(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_SILENCE_RELEASE_PENDING, false)

    fun setSilenceReleasePending(ctx: Context, pending: Boolean) {
        sp(ctx).edit().putBoolean(KEY_SILENCE_RELEASE_PENDING, pending).apply()
    }

    /** A ringer mode saved before AI answering silenced the phone; null when none was saved. */
    fun ownerRingerBeforeAi(ctx: Context): Int? =
        if (sp(ctx).contains(KEY_OWNER_RINGER_BEFORE_AI)) sp(ctx).getInt(KEY_OWNER_RINGER_BEFORE_AI, -1) else null

    fun ownerDndAllowsBeforeAi(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_OWNER_DND_ALLOWS_BEFORE_AI, true)

    fun hasOwnerBeforeQuiet(ctx: Context): Boolean = sp(ctx).contains(KEY_OWNER_RINGER_BEFORE_AI)

    /** First record only. Not a setting the owner sees. */
    fun saveOwnerBeforeQuiet(ctx: Context, ringerMode: Int, dndAllowsCall: Boolean) {
        if (hasOwnerBeforeQuiet(ctx)) return
        sp(ctx).edit()
            .putInt(KEY_OWNER_RINGER_BEFORE_AI, ringerMode)
            .putBoolean(KEY_OWNER_DND_ALLOWS_BEFORE_AI, dndAllowsCall)
            .apply()
    }

    fun clearOwnerBeforeQuiet(ctx: Context) {
        sp(ctx).edit()
            .remove(KEY_OWNER_RINGER_BEFORE_AI)
            .remove(KEY_OWNER_DND_ALLOWS_BEFORE_AI)
            .apply()
    }

    /** Standalone edition: keep pinned "AI 正在幫你接電話" notification visible when idle (default true). */
    fun isStandalonePersistentNotif(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_PERSISTENT_NOTIF, true)

    fun setStandalonePersistentNotif(ctx: Context, enabled: Boolean) {
        sp(ctx).edit().putBoolean(KEY_STANDALONE_PERSISTENT_NOTIF, enabled).apply()
    }

    /** Standalone edition: post local call summary Android notifications after AI calls (default true). */
    fun isStandaloneCallSummaryNotif(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_CALL_SUMMARY_NOTIF, true)

    fun setStandaloneCallSummaryNotif(ctx: Context, enabled: Boolean) {
        sp(ctx).edit().putBoolean(KEY_STANDALONE_CALL_SUMMARY_NOTIF, enabled).apply()
    }

    /** Standalone edition: how whitelist/important callers are handled locally. */
    fun standaloneWhitelistAction(ctx: Context): String =
        normalizeWhitelistAction(sp(ctx).getString(KEY_STANDALONE_WHITELIST_ACTION, WHITELIST_ACTION_URGENT_PROMPT).orEmpty())

    fun setStandaloneWhitelistAction(ctx: Context, action: String) {
        sp(ctx).edit().putString(KEY_STANDALONE_WHITELIST_ACTION, normalizeWhitelistAction(action)).apply()
    }

    fun normalizeWhitelistAction(raw: String): String =
        when (raw.trim().lowercase()) {
            WHITELIST_ACTION_RING_PHONE -> WHITELIST_ACTION_RING_PHONE
            WHITELIST_ACTION_FORWARD_NUMBER -> WHITELIST_ACTION_FORWARD_NUMBER
            WHITELIST_ACTION_AI_ONLY -> WHITELIST_ACTION_AI_ONLY
            else -> WHITELIST_ACTION_URGENT_PROMPT
        }

    /** Standalone edition: automatically switch AI on/off with system DND transitions. */
    fun isStandaloneDndAutoAi(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_DND_AUTO_AI, false)

    fun setStandaloneDndAutoAi(ctx: Context, enabled: Boolean) {
        val editor = sp(ctx).edit().putBoolean(KEY_STANDALONE_DND_AUTO_AI, enabled)
        if (!enabled) editor.remove(KEY_STANDALONE_LAST_DND_ACTIVE)
        editor.apply()
    }

    /** Standalone edition: trigger AI auto-switch on any system DND mode, not only the dedicated rule. */
    fun isStandaloneDndAnyMode(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_DND_ANY_MODE, true)

    /** The app's own theme choice ("auto", "light" or "dark"), mirrored from the page by [setAppThemeMode]. */
    fun appThemeMode(ctx: Context): String =
        sp(ctx).getString(KEY_APP_THEME_MODE, "auto")?.takeIf { it == "light" || it == "dark" } ?: "auto"

    fun setAppThemeMode(ctx: Context, mode: String) {
        sp(ctx).edit().putString(KEY_APP_THEME_MODE, if (mode == "light" || mode == "dark") mode else "auto").apply()
    }

    /** The language the page shows (a BCP 47 tag such as "zh-TW"); "" = follow the phone. */
    fun appLanguage(ctx: Context): String = sp(ctx).getString(KEY_APP_LANGUAGE, "").orEmpty()

    /** [ctx] with the app's language for strings (notifications); [ctx] itself when it follows the phone. */
    fun localized(ctx: Context): Context = try {
        val locale = appLanguage(ctx).takeIf { it.isNotBlank() }?.let { java.util.Locale.forLanguageTag(it) }
        if (locale == null || locale.language.isEmpty()) {
            ctx
        } else {
            val cfg = android.content.res.Configuration(ctx.resources.configuration)
            cfg.setLocale(locale)
            ctx.createConfigurationContext(cfg)
        }
    } catch (_: Exception) {
        ctx
    }

    fun setAppLanguage(ctx: Context, tag: String) {
        sp(ctx).edit().putString(KEY_APP_LANGUAGE, tag.trim().take(35)).apply()
    }

    fun setStandaloneDndAnyMode(ctx: Context, enabled: Boolean) {
        sp(ctx).edit().putBoolean(KEY_STANDALONE_DND_ANY_MODE, enabled).apply()
    }

    /** Persisted system ID of Bageo's dedicated AutomaticZenRule. */
    fun standaloneDndRuleId(ctx: Context): String =
        sp(ctx).getString(KEY_STANDALONE_DND_RULE_ID, "").orEmpty()

    fun setStandaloneDndRuleId(ctx: Context, ruleId: String) {
        sp(ctx).edit().putString(KEY_STANDALONE_DND_RULE_ID, ruleId.trim()).apply()
    }

    /** Version of the look and behavior the dedicated rule was last written with (0 = an older app's rule). */
    fun standaloneDndRuleVersion(ctx: Context): Int =
        sp(ctx).getInt(KEY_STANDALONE_DND_RULE_VERSION, 0)

    /**
     * [mirrors]: the rule is the Android 15 mode that can be turned on by hand and silences
     * nothing, so Bageo keeps it on exactly while the phone is in AI mode.
     */
    fun setStandaloneDndRuleVersion(ctx: Context, version: Int, mirrors: Boolean) {
        sp(ctx).edit()
            .putInt(KEY_STANDALONE_DND_RULE_VERSION, version)
            .putBoolean(KEY_STANDALONE_DND_RULE_MIRRORS, mirrors)
            .apply()
    }

    fun standaloneDndRuleMirrors(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_DND_RULE_MIRRORS, false)

    /** The owner deleted the rule in Settings: it is made again only from the console. */
    fun isStandaloneDndRuleDismissed(ctx: Context): Boolean =
        sp(ctx).getBoolean(KEY_STANDALONE_DND_RULE_DISMISSED, false)

    fun setStandaloneDndRuleDismissed(ctx: Context, dismissed: Boolean) {
        val editor = sp(ctx).edit().putBoolean(KEY_STANDALONE_DND_RULE_DISMISSED, dismissed)
        if (dismissed) {
            editor.remove(KEY_STANDALONE_DND_RULE_ID)
                .remove(KEY_STANDALONE_DND_RULE_VERSION)
                .remove(KEY_STANDALONE_DND_RULE_MIRRORS)
        }
        editor.apply()
    }

    /** Last system DND active state seen by [DedicatedDndManager] (`null` = not yet observed). */
    fun lastStandaloneDndActive(ctx: Context): Boolean? =
        when (sp(ctx).getInt(KEY_STANDALONE_LAST_DND_ACTIVE, -1)) {
            1 -> true
            0 -> false
            else -> null
        }

    fun setLastStandaloneDndActive(ctx: Context, active: Boolean) {
        sp(ctx).edit().putInt(KEY_STANDALONE_LAST_DND_ACTIVE, if (active) 1 else 0).apply()
    }

    /** Epoch ms when the user last manually toggled AI/normal mode on the phone. */
    fun lastManualModeSwitchAt(ctx: Context): Long =
        sp(ctx).getLong(KEY_STANDALONE_MANUAL_MODE_AT, 0L)

    fun markManualModeSwitch(ctx: Context, nowMs: Long = System.currentTimeMillis()) {
        sp(ctx).edit().putLong(KEY_STANDALONE_MANUAL_MODE_AT, nowMs).apply()
    }

    /** Epoch ms when Do Not Disturb last turned AI answering on (0 = never). */
    fun dndAiAt(ctx: Context): Long =
        sp(ctx).getLong(KEY_STANDALONE_DND_AI_AT, 0L)

    fun markDndAi(ctx: Context, nowMs: Long = System.currentTimeMillis()) {
        sp(ctx).edit().putLong(KEY_STANDALONE_DND_AI_AT, nowMs).apply()
    }

    /** The phone calendar Bageo writes into; null = none picked. Ids only mean something on this phone. */
    fun calendarWrite(ctx: Context): Long? =
        sp(ctx).getLong(KEY_CALENDAR_WRITE, NO_CALENDAR).takeIf { it != NO_CALENDAR }

    fun setCalendarWrite(ctx: Context, id: Long?) {
        sp(ctx).edit().putLong(KEY_CALENDAR_WRITE, id ?: NO_CALENDAR).apply()
    }

    /** Phone calendars Bageo does not look at. */
    fun calendarExcluded(ctx: Context): Set<Long> =
        sp(ctx).getStringSet(KEY_CALENDAR_EXCLUDED, null).orEmpty().mapNotNull { it.toLongOrNull() }.toSet()

    fun setCalendarExcluded(ctx: Context, ids: Set<Long>) {
        sp(ctx).edit().putStringSet(KEY_CALENDAR_EXCLUDED, ids.map { it.toString() }.toSet()).apply()
    }

    /** Event id to calendar id for the events Bageo wrote or looked at, oldest first. */
    fun calendarEvents(ctx: Context): Map<Long, Long> {
        val out = LinkedHashMap<Long, Long>()
        for (pair in sp(ctx).getString(KEY_CALENDAR_EVENTS, "").orEmpty().split(',')) {
            val event = pair.substringBefore(':').toLongOrNull() ?: continue
            out[event] = pair.substringAfter(':').toLongOrNull() ?: continue
        }
        return out
    }

    fun rememberCalendarEvent(ctx: Context, eventId: Long, calendarId: Long) {
        val kept = LinkedHashMap(calendarEvents(ctx))
        if (kept[eventId] == calendarId) return
        kept.remove(eventId)
        kept[eventId] = calendarId
        val text = kept.entries.toList().takeLast(MAX_CALENDAR_EVENTS).joinToString(",") { "${it.key}:${it.value}" }
        sp(ctx).edit().putString(KEY_CALENDAR_EVENTS, text).apply()
    }

    private const val KEY_CALENDAR_EVENTS = "CALENDAR_EVENT_CALENDARS"
    private const val MAX_CALENDAR_EVENTS = 500
    private const val KEY_CALENDAR_WRITE = "CALENDAR_WRITE_ID"
    private const val KEY_CALENDAR_EXCLUDED = "CALENDAR_EXCLUDED_IDS"
    private const val NO_CALENDAR = -1L
    private const val NO_SUB_ID = -1
}
