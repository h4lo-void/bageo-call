// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

import android.content.Context
import android.util.Log
import com.pixelcallai.streamer.BuildConfig
import com.pixelcallai.streamer.EmbeddedAgent
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executors

/** Which lines of a call to translate (plan 3.9). No Android classes: unit tests run these. */
object LiveTranslatorRules {
    const val SERVICE_BATCH = 20
    const val SERVICE_GAP_MS = 4_000L

    /**
     * Finished caller and AI lines not translated or asked yet. None when translating is off
     * for good (`n.live.translate=off`) or for this call (the owner turned it off), and none
     * the agent already marked as the owner's language. No length limit: a three-letter
     * Chinese, Japanese or Korean line counts.
     */
    fun pick(s: LiveState, setting: String, asked: Set<String>): List<LiveLine> {
        if (setting == "off" || s.translateDismissed) return emptyList()
        if (s.phase != LivePhase.AI_ANSWERING && s.phase != LivePhase.OWNER_TOOK_OVER) return emptyList()
        return s.lines.filter { l ->
            l.final &&
                (l.who == Who.CALLER || l.who == Who.AI) &&
                l.tr == null &&
                hasWords(l.text) &&
                !sameLanguage(l.lang, s.ownerLang) &&
                key(s.call, l) !in asked
        }
    }

    fun key(call: String, l: LiveLine): String = call + "\u0000" + l.id + "\u0000" + l.text

    /** Letters or digits left once spaces and punctuation are gone (marks ride on their letters). */
    fun hasWords(text: String): Boolean {
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            if (Character.isLetterOrDigit(cp)) return true
            i += Character.charCount(cp)
        }
        return false
    }

    /** Same language as far as translating goes: the first subtag (`zh-TW` and `zh-CN` both are `zh`). Unknown is not the same. */
    fun sameLanguage(lineLang: String?, ownerLang: String): Boolean {
        val a = primary(lineLang ?: return false) ?: return false
        val b = primary(ownerLang) ?: return false
        return a == b
    }

    private fun primary(tag: String): String? {
        val p = tag.trim().replace('_', '-').substringBefore('-').lowercase()
        if (p.isEmpty()) return null
        return when (p) {
            "cmn" -> "zh"
            "iw" -> "he"
            "in" -> "id"
            else -> p
        }
    }
}

/**
 * Translates finished lines off the main thread: the phone's own translation first
 * ([LiveTranslatorDevice]), the summary's service for the rest (one batch every 4 s at most,
 * like the web page). Results go back to [LiveCallHub].
 */
object LiveTranslator {
    private const val TAG = "LiveTranslator"
    private val exec = Executors.newSingleThreadExecutor { r -> Thread(r, "live-translate").apply { isDaemon = true } }
    private val asked = HashSet<String>()
    private var askedCall = ""

    @Volatile
    private var lastServiceAt = 0L

    fun onState(ctx: Context, s: LiveState?) {
        if (!BuildConfig.STANDALONE || s == null) return
        val setting = try {
            NotifyPolicy.settings(ctx).liveTranslate
        } catch (_: Exception) {
            "auto"
        }
        val picks = synchronized(asked) {
            if (askedCall != s.call) {
                asked.clear()
                askedCall = s.call
            }
            val p = LiveTranslatorRules.pick(s, setting, asked)
            p.forEach { asked += LiveTranslatorRules.key(s.call, it) }
            p
        }
        if (picks.isEmpty()) return
        val app = ctx.applicationContext
        exec.execute { run(app, s.call, s.recordId, s.ownerLang, picks) }
    }

    private fun run(ctx: Context, call: String, recordId: String?, target: String, picks: List<LiveLine>) {
        val numbered = picks.mapIndexed { i, l -> i to l.text }
        val got = HashMap<Int, String>()
        try {
            for ((i, t) in LiveTranslatorDevice.translate(ctx, target, numbered)) if (t.isNotBlank()) got[i] = t
        } catch (e: Exception) {
            Log.w(TAG, "on-device translation failed: ${e.javaClass.simpleName}")
        }
        val rest = numbered.filter { it.first !in got }
        if (rest.isNotEmpty() && !recordId.isNullOrBlank() && LiveCallHub.state()?.call == call) {
            for (batch in rest.chunked(LiveTranslatorRules.SERVICE_BATCH)) {
                val wait = lastServiceAt + LiveTranslatorRules.SERVICE_GAP_MS - System.currentTimeMillis()
                if (wait > 0) Thread.sleep(wait)
                lastServiceAt = System.currentTimeMillis()
                got.putAll(service(recordId, batch))
            }
        }
        if (got.isEmpty()) return
        val out = got.mapNotNull { (i, t) -> picks.getOrNull(i)?.let { Triple(it.id, it.text, t) } }
        LiveCallHub.applyTranslations(ctx, call, out)
        Log.i(TAG, "translated lines=${out.size} asked=${picks.size}")
    }

    private fun service(recordId: String, batch: List<Pair<Int, String>>): Map<Int, String> {
        val body = JSONObject().put(
            "lines",
            JSONArray().apply { batch.forEach { (i, t) -> put(JSONObject().put("i", i).put("text", t)) } },
        )
        val res = EmbeddedAgent.http(
            "POST",
            "/calls/api/call/" + java.net.URLEncoder.encode(recordId, "UTF-8") + "/live/translate",
            mapOf("X-Bageo-Console" to "1", "Content-Type" to "application/json"),
            body.toString().toByteArray(Charsets.UTF_8),
        ) ?: return emptyMap()
        if (!res.ok) return emptyMap()
        return try {
            val arr = JSONObject(String(res.body, Charsets.UTF_8)).optJSONArray("lines") ?: return emptyMap()
            val out = HashMap<Int, String>()
            for (k in 0 until arr.length()) {
                val o = arr.optJSONObject(k) ?: continue
                val t = o.optString("text").trim()
                if (t.isNotEmpty() && o.has("i")) out[o.optInt("i")] = t
            }
            out
        } catch (_: Exception) {
            emptyMap()
        }
    }
}
