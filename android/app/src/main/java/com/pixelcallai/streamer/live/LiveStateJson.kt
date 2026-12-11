// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer.live

/**
 * One [LiveState] as JSON, for the web page bridge (`BageoLive.getState()`, `__bageoLive`).
 * Names follow the wire format (snake case). The page reads every value as text, never as HTML.
 */
object LiveStateJson {
    fun write(s: LiveState?): String {
        if (s == null) return ""
        val o = linkedMapOf<String, LiveJson.Json>(
            "v" to num(1),
            "call" to str(s.call),
            "record_id" to (s.recordId?.let { str(it) } ?: LiveJson.Null),
            "instance_id" to num(s.instanceId),
            "phase" to str(phaseName(s.phase)),
            "mode" to str(s.mode),
            "caller" to LiveJson.Obj(
                linkedMapOf(
                    "number" to str(s.callerNumber),
                    "name" to str(s.callerName),
                    "region" to str(s.region.orEmpty()),
                    "kind" to str(s.kind.orEmpty()),
                ),
            ),
            "last" to (s.last?.let { last ->
                LiveJson.Obj(
                    linkedMapOf(
                        "at" to str(last.atIso),
                        "text" to str(last.text),
                        "flag" to str(last.flag.orEmpty()),
                    ),
                )
            } ?: LiveJson.Null),
            "lines" to LiveJson.Arr(s.lines.map { line(it) }),
            "verdict" to (s.verdict?.let { verdict(it) } ?: LiveJson.Null),
            "ai_speaking" to LiveJson.Bool(s.aiSpeaking),
            "started_at_ms" to num(s.startedAtMs),
            "ring_ends_at_ms" to num(s.ringEndsAtMs),
            "lang" to str(s.ownerLang),
            "dir" to str(if (s.rtl) "rtl" else "ltr"),
            "labels" to LiveJson.Obj(s.labels.mapValues { str(it.value) }),
            "translate_active" to LiveJson.Bool(s.translateActive),
            "translate_dismissed" to LiveJson.Bool(s.translateDismissed),
            "notes" to LiveJson.Arr(
                s.notes.map {
                    LiveJson.Obj(
                        linkedMapOf(
                            "nid" to str(it.nid),
                            "status" to str(it.status.name.lowercase()),
                            "why" to (it.why?.let { w -> str(w) } ?: LiveJson.Null),
                        ),
                    )
                },
            ),
            "note_notice" to (s.noteNotice?.let { str(it) } ?: LiveJson.Null),
        )
        return LiveJson.write(LiveJson.Obj(o))
    }

    fun phaseName(p: LivePhase): String = when (p) {
        LivePhase.RINGING -> "ringing"
        LivePhase.AI_ANSWERING -> "ai_answering"
        LivePhase.OWNER_TOOK_OVER -> "owner_took_over"
        LivePhase.ENDED -> "ended"
    }

    private fun line(l: LiveLine): LiveJson.Json = LiveJson.Obj(
        linkedMapOf(
            "id" to str(l.id),
            "who" to str(LiveFrames.whoName(l.who)),
            "text" to str(l.text),
            "final" to LiveJson.Bool(l.final),
            "lang" to (l.lang?.let { str(it) } ?: LiveJson.Null),
            "tr" to (l.tr?.let { str(it) } ?: LiveJson.Null),
            "nid" to (l.nid?.let { str(it) } ?: LiveJson.Null),
        ),
    )

    private fun verdict(v: LiveVerdict): LiveJson.Json = LiveJson.Obj(
        linkedMapOf(
            "kind" to str(v.kind),
            "scenario" to str(v.scenario.orEmpty()),
            "headline" to str(v.headline),
            "advice" to str(v.advice.orEmpty()),
            "confidence" to str(v.confidence),
            "urgent" to LiveJson.Bool(v.urgent),
            "released" to LiveJson.Bool(v.released),
        ),
    )

    private fun str(s: String) = LiveJson.Str(s)

    private fun num(n: Long) = LiveJson.Num(n.toString())

    private fun num(n: Int) = LiveJson.Num(n.toString())
}
