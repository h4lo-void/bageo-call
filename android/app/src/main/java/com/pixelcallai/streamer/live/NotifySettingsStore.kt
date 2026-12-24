// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context
import android.content.SharedPreferences

/** String key/value storage behind the notify settings, so the rules can run without Android. */
interface NotifyKv {
    fun get(key: String): String?
    fun put(key: String, value: String)
    fun remove(key: String)
    fun keysWithPrefix(prefix: String): List<String>
}

class MemoryNotifyKv : NotifyKv {
    val map = linkedMapOf<String, String>()
    override fun get(key: String): String? = map[key]
    override fun put(key: String, value: String) {
        map[key] = value
    }

    override fun remove(key: String) {
        map.remove(key)
    }

    override fun keysWithPrefix(prefix: String): List<String> = map.keys.filter { it.startsWith(prefix) }
}

internal class PrefsNotifyKv(private val sp: SharedPreferences) : NotifyKv {
    override fun get(key: String): String? = sp.getString(key, null)
    override fun put(key: String, value: String) {
        sp.edit().putString(key, value).apply()
    }

    override fun remove(key: String) {
        sp.edit().remove(key).apply()
    }

    override fun keysWithPrefix(prefix: String): List<String> = sp.all.keys.filter { it.startsWith(prefix) }
}

/**
 * Notify settings (plan 3.7). Device-protected storage `bageo_notify`, so the ring and
 * lock-screen notifications can read it before the first unlock.
 * Keys: `n.all.on` (every phone notification; chat forwarding is not part of it),
 * `n.<event>.on|style|sound|vibrate|lock`, `n.live.translate`, `n.ring_preview.on`,
 * `n.float.x|y`. Defaults come from [NotifyDefaults] (section 12 applied). Keys an
 * older version stored that are not listed here are never read.
 */
object NotifySettingsStore {
    const val PREFS_NAME = "bageo_notify"

    private const val KEY_MIGRATED = "n.migrated"
    private const val LABEL_PREFIX = "n.label."
    private const val KEY_OLD_RING_SECS = "n.ring_preview.secs"
    private const val KEY_RING_ADOPTED = "n.ring_preview.adopted"

    /**
     * 2.7.6 rang this long when the preview was on and nobody had picked a time.
     * Only an upgrade that has not adopted yet still uses it.
     */
    const val RING_PREVIEW_SECS_LEGACY = 6

    private val STYLES = setOf("full", "float", "banner", "tray")
    private val LOCKS = setOf("system", "full", "hidden")
    private val SWITCH = setOf("auto", "off")

    fun kv(ctx: Context): NotifyKv {
        val app = ctx.applicationContext ?: ctx
        val storage = app.createDeviceProtectedStorageContext()
        return PrefsNotifyKv(storage.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE))
    }

    fun eventOfKey(key: String): NotifyEvent? = NotifyEvent.entries.firstOrNull { NotifyDefaults.eventKey(it) == key }

    fun load(kv: NotifyKv): NotifySettings {
        val d = NotifyDefaults.settings()
        return NotifySettings(
            events = NotifyEvent.entries.associateWith { event(kv, it) },
            liveTranslate = pick(kv.get("n.live.translate"), SWITCH, d.liveTranslate),
            ringPreviewOn = bool(kv.get("n.ring_preview.on"), d.ringPreviewOn),
            allOn = allOn(kv),
        )
    }

    fun allOn(kv: NotifyKv): Boolean = bool(kv.get("n.all.on"), true)

    /** These two ask the owner to take a call: the phone still rings for them when all notifications are off. */
    fun stillRings(e: NotifyEvent): Boolean = e == NotifyEvent.IMPORTANT_CALL || e == NotifyEvent.URGENT

    /** What an event does now: its own settings, switched off while all phone notifications are off. */
    fun effective(kv: NotifyKv, e: NotifyEvent): EventSetting =
        event(kv, e).let { if (stillRings(e) || allOn(kv)) it else it.copy(on = false) }

    fun event(kv: NotifyKv, e: NotifyEvent): EventSetting {
        val d = NotifyDefaults.settings().events.getValue(e)
        val k = NotifyDefaults.eventKey(e)
        return EventSetting(
            on = bool(kv.get("n.$k.on"), d.on),
            style = pick(kv.get("n.$k.style"), STYLES, d.style),
            sound = onOff(kv.get("n.$k.sound"), d.sound),
            vibrate = onOff(kv.get("n.$k.vibrate"), d.vibrate),
            lock = pick(kv.get("n.$k.lock"), LOCKS, d.lock),
        )
    }

    /**
     * The ring preview's own seconds from an older version, which now shares Bageo's ring time;
     * null when there are none. They hold until [dropOldRingPreviewSecs], once Bageo has them.
     */
    fun oldRingPreviewSecs(kv: NotifyKv): Int? =
        kv.get(KEY_OLD_RING_SECS)?.trim()?.toIntOrNull()?.let { LiveFrames.clampRingPreviewSecs(it) }

    fun dropOldRingPreviewSecs(kv: NotifyKv) = kv.remove(KEY_OLD_RING_SECS)

    /** The old preview time has already become Bageo's, once. */
    fun ringSecsAdopted(kv: NotifyKv): Boolean = kv.get(KEY_RING_ADOPTED) != null

    fun markRingSecsAdopted(kv: NotifyKv) {
        kv.put(KEY_RING_ADOPTED, "1")
    }

    /**
     * Seconds an older build would have rung, until they are Bageo's. Null: use
     * `answer_ring_ms`.
     *
     * [standalone] is false for the computer-linked app. It shares this file and
     * never adopts, so a missing mark must not become [RING_PREVIEW_SECS_LEGACY].
     */
    fun legacyRingSecs(kv: NotifyKv, previewOn: Boolean, standalone: Boolean): Int? {
        oldRingPreviewSecs(kv)?.let { return it }
        if (!standalone || ringSecsAdopted(kv) || !previewOn) return null
        return RING_PREVIEW_SECS_LEGACY
    }

    /**
     * What adopting the old ring time writes into `answer_ring_ms`, and whether
     * the mark may be stored. [patchOk] is that write; ignored when nothing is written.
     */
    data class RingAdopt(val writeMs: Int?, val mark: Boolean)

    fun planRingAdopt(storedSecs: Int?, previewOn: Boolean, already: Boolean, patchOk: Boolean): RingAdopt {
        if (already) return RingAdopt(null, true)
        val secs = storedSecs ?: if (previewOn) RING_PREVIEW_SECS_LEGACY else null
        if (previewOn && secs != null) {
            if (!patchOk) return RingAdopt(secs * 1000, false)
            return RingAdopt(secs * 1000, true)
        }
        return RingAdopt(null, true)
    }

    /**
     * One write from the settings page. `group` is an event key (`summary`) or `all`, `live`,
     * `ring_preview`, `float`. Returns false when the group, field or value is not accepted.
     */
    fun set(kv: NotifyKv, group: String, field: String, value: String): Boolean {
        val v = value.trim()
        val event = eventOfKey(group)
        if (event != null) {
            return when (field) {
                "on" -> parseBool(v)?.let { kv.put("n.$group.on", it.toString()) } != null
                "style" -> if (v in STYLES) { kv.put("n.$group.style", v); true } else false
                "sound", "vibrate" -> parseBool(v)?.let { kv.put("n.$group.$field", if (it) "on" else "off") } != null
                "lock" -> if (v in LOCKS) { kv.put("n.$group.lock", v); true } else false
                else -> false
            }
        }
        return when (group to field) {
            "all" to "on" -> parseBool(v)?.let { kv.put("n.all.on", it.toString()) } != null
            "live" to "translate" -> if (v in SWITCH) { kv.put("n.live.translate", v); true } else false
            "ring_preview" to "on" -> parseBool(v)?.let { kv.put("n.ring_preview.on", it.toString()) } != null
            "float" to "x", "float" to "y" -> v.toDoubleOrNull()?.takeIf { !it.isNaN() && !it.isInfinite() }?.let {
                kv.put("n.float.$field", it.coerceIn(0.0, 1.0).toString())
            } != null
            else -> false
        }
    }

    fun floatPosition(kv: NotifyKv): Pair<Double, Double>? {
        val x = kv.get("n.float.x")?.toDoubleOrNull() ?: return null
        val y = kv.get("n.float.y")?.toDoubleOrNull() ?: return null
        return x.coerceIn(0.0, 1.0) to y.coerceIn(0.0, 1.0)
    }

    /**
     * Old standalone switch `summary_notif=false` becomes `summary.on=false`, once.
     * `persistent_notif` has no event of its own (the idle notice is the silent service channel,
     * not one of the eight), so it keeps living in `Prefs`. Pass null when the old value cannot be read yet.
     */
    fun isMigrated(kv: NotifyKv): Boolean = kv.get(KEY_MIGRATED) != null

    fun migrateLegacy(kv: NotifyKv, legacySummaryNotif: Boolean?): Boolean {
        if (kv.get(KEY_MIGRATED) != null) return false
        if (legacySummaryNotif == null) return false
        if (!legacySummaryNotif) kv.put("n.summary.on", "false")
        kv.put(KEY_MIGRATED, "1")
        return true
    }

    /** Names the agent sent in `ui_labels`, kept for the channel names when no call is running. */
    fun putLabels(kv: NotifyKv, labels: Map<String, String>) {
        for (k in kv.keysWithPrefix(LABEL_PREFIX)) kv.remove(k)
        for ((k, v) in labels) if (k.startsWith("evt_") && v.isNotBlank()) kv.put(LABEL_PREFIX + k, v)
    }

    fun label(kv: NotifyKv, key: String): String? = kv.get(LABEL_PREFIX + key)?.takeIf { it.isNotBlank() }

    private fun parseBool(v: String): Boolean? = when (v.lowercase()) {
        "true", "on", "1" -> true
        "false", "off", "0" -> false
        else -> null
    }

    private fun bool(raw: String?, d: Boolean): Boolean = raw?.let { parseBool(it.trim()) } ?: d

    private fun onOff(raw: String?, d: Boolean): Boolean = bool(raw, d)

    private fun pick(raw: String?, allowed: Set<String>, d: String): String =
        raw?.trim()?.takeIf { it in allowed } ?: d
}
