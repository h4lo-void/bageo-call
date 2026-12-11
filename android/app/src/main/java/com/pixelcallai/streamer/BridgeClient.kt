// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.util.Log
import org.java_websocket.client.WebSocketClient
import org.java_websocket.drafts.Draft_6455
import org.java_websocket.handshake.ServerHandshake
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.net.URI
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class BridgeClient(
    private val url: String,
    private val onBinary: (ByteArray) -> Unit,
    private val onText: (String) -> Unit,
    private val pcmDumpDir: File? = null,
    /** When true, only wait for agent `ready` — no hello/media session / no IVR start. */
    private val probeOnly: Boolean = false,
    private val onAgentReady: (() -> Unit)? = null,
    /**
     * The connection closed or failed without [close] being called (agent gone, network
     * lost, no pong within [CONNECTION_LOST_TIMEOUT_S]). Runs on the socket's thread.
     */
    private val onDisconnected: ((String) -> Unit)? = null,
    /** The link key Bageo handed over USB (bridge flavor); see [PhoneLinkAuth]. */
    private val linkKey: String? = null,
    /** The phone's connection addresses: with a pinned one, [url] is not used unchecked. */
    private val candidates: List<String> = emptyList(),
) {
    private var client: WebSocketClient? = null
    private val open = AtomicBoolean(false)
    /** The open connection is one the phone works with ([PhoneLinkAuth.trusted]). */
    @Volatile private var trusted = false
    /** [close] was called: the close that follows is ours, not a lost connection. */
    private val closedLocally = AtomicBoolean(false)
    /** Call audio frames dropped while the connection was not open (logged once). */
    private val droppedPcm = AtomicLong(0)
    private val agentReady = AtomicBoolean(false)
    private val ttsBytes = AtomicLong(0)
    private var ttsFrames = 0
    private var dumpStream: FileOutputStream? = null
    private var debugSerial: String = "unknown"
    /** JSON queued before WS open (local menu events). */
    private val pendingJson = java.util.concurrent.ConcurrentLinkedQueue<JSONObject>()

    fun isOpen(): Boolean = open.get() && client?.isOpen == true
    fun isAgentReady(): Boolean = agentReady.get()

    fun connect(
        serial: String,
        callerId: String,
        sampleRate: Int,
        simCountry: String = "",
        /** Subscription id of the SIM the call uses; not sent when unknown. */
        simSubId: Int? = null,
        /**
         * `outbound` when this session is the agent's own dial, `incoming` otherwise.
         * Always sent, so the agent can tell this app from an older one that omits it.
         */
        direction: String = HELLO_DIRECTION_INCOMING,
        /** The agent's `place_call` id when [direction] is outbound; empty otherwise. */
        callId: String = "",
    ) {
        debugSerial = serial
        agentReady.set(false)
        // The link check: Bageo proves itself before the call's details go out.
        // Without the key only to a wss:// address ([PhoneLinkAuth.mediaPlan]): never plain and unchecked.
        val session = when (val plan = PhoneLinkAuth.mediaPlan(EmbeddedAgent.linkPlan(linkKey), url, candidates)) {
            is PhoneLinkAuth.Plan.Check -> plan.session
            PhoneLinkAuth.Plan.Legacy -> null
            PhoneLinkAuth.Plan.Refuse -> {
                Log.w(TAG, "bridge not opened: no link key for ${Prefs.redactUrl(url)} serial=$serial")
                onDisconnected?.invoke("no link key")
                return
            }
        }
        val ws = object : WebSocketClient(URI(url), Draft_6455(), session?.headers(), 0) {
            override fun onOpen(handshakedata: ServerHandshake?) {
                if (session != null && !session.verifyHost(
                        handshakedata?.getFieldValue(PhoneLinkAuth.HEADER_SNONCE),
                        handshakedata?.getFieldValue(PhoneLinkAuth.HEADER_PROOF),
                    )
                ) {
                    Log.w(TAG, "bridge ${Prefs.redactUrl(url)}: the link check failed; closing before hello")
                    try {
                        close()
                    } catch (_: Exception) {
                    }
                    return
                }
                trusted = PhoneLinkAuth.trusted(session != null, url)
                open.set(true)
                droppedPcm.set(0)
                if (probeOnly) {
                    Log.i(TAG, "bridge probe open ${Prefs.redactUrl(url)} serial=$serial (wait ready, no hello)")
                    return
                }
                val hello = mediaHello(
                    serial = serial,
                    callerId = callerId,
                    sampleRate = sampleRate,
                    simCountry = simCountry,
                    simSubId = simSubId,
                    direction = direction,
                    callId = callId,
                    localMenu = BuildConfig.LOCAL_MENU_ENABLED,
                    model = DeviceName.display,
                    appVersion = BuildConfig.VERSION_NAME,
                )
                session?.helloProof()?.let { hello.put("link_proof", it) }
                send(hello.toString())
                val ringing = JSONObject()
                    .put("type", "ringing")
                    .put("serial", serial)
                    .put("caller_id", callerId)
                send(ringing.toString())
                flushPending()
                Log.i(
                    TAG,
                    "bridge open ${Prefs.redactUrl(url)}; sent hello+ringing local_menu=${BuildConfig.LOCAL_MENU_ENABLED} serial=$serial caller=$callerId",
                )
            }

            override fun onMessage(message: String?) {
                if (message == null) return
                try {
                    val obj = JSONObject(message)
                    val t = obj.optString("type")
                    if (t == "ready" || t == "hello_ack" || t == "hello_ok") {
                        if (!agentReady.getAndSet(true)) {
                            Log.i(TAG, "agent ready type=$t serial=$debugSerial probe=$probeOnly")
                            onAgentReady?.invoke()
                        }
                    }
                    if (!PhoneLinkAuth.mediaMessageAllowed(t, trusted)) {
                        // Nothing vouches for this connection: no dialing from it.
                        Log.w(TAG, "bridge $t on an unchecked connection: ignored")
                        return
                    }
                } catch (_: Exception) {
                }
                if (!probeOnly) {
                    onText(message)
                }
                if (probeOnly) return
                try {
                    val obj = JSONObject(message)
                    when (obj.optString("type")) {
                        "hello_ack", "hello_ok", "ack", "ready" -> {
                            Log.i(TAG, "TEXT ${obj.optString("type")}: $message")
                        }
                        "tts_start" -> {
                            ttsBytes.set(0)
                            ttsFrames = 0
                            openDump()
                            Log.i(TAG, "TEXT tts_start (PLAY_TTS_LOCALLY=false; uplink/file only)")
                        }
                        "tts_end" -> {
                            closeDump()
                            Log.i(TAG, "TEXT tts_end frames=$ttsFrames bytes=${ttsBytes.get()}")
                        }
                        "hangup" -> {
                            Log.i(TAG, "TEXT hangup from agent: $message")
                        }
                        "dtmf" -> {
                            Log.i(
                                TAG,
                                "TEXT dtmf digit=${obj.optString("digit")} conf=${obj.optDouble("confidence")}",
                            )
                        }
                        else -> Log.i(TAG, "TEXT type=${obj.optString("type")} len=${message.length}")
                    }
                } catch (_: Exception) {
                    Log.i(TAG, "TEXT raw len=${message.length}")
                }
            }

            override fun onMessage(bytes: ByteBuffer?) {
                if (probeOnly) return
                if (bytes == null) return
                val arr = ByteArray(bytes.remaining())
                bytes.get(arr)
                ttsFrames++
                ttsBytes.addAndGet(arr.size.toLong())
                // Rate-limit logs — high-volume binary relay must not stall the USB path.
                if (ttsFrames <= 3 || ttsFrames % 50 == 0) {
                    Log.i(TAG, "PCM frame#$ttsFrames bytes=${arr.size} total=${ttsBytes.get()} serial=$debugSerial")
                }
                try {
                    dumpStream?.write(arr)
                } catch (e: Exception) {
                    Log.w(TAG, "pcm dump write failed: ${e.message}")
                }
                onBinary(arr)
            }

            override fun onClose(code: Int, reason: String?, remote: Boolean) {
                open.set(false)
                closeDump()
                Log.w(
                    TAG,
                    "bridge closed code=$code reason=$reason remote=$remote probe=$probeOnly " +
                        "droppedPcmFrames=${droppedPcm.get()}",
                )
                if (!closedLocally.get()) onDisconnected?.invoke("closed code=$code remote=$remote")
            }

            override fun onError(ex: Exception?) {
                Log.e(TAG, "bridge error", ex)
                if (!closedLocally.get()) onDisconnected?.invoke("error ${ex?.javaClass?.simpleName}")
            }

            override fun onSetSSLParameters(sslParameters: javax.net.ssl.SSLParameters) {
                TlsPinning.configureSslParameters(sslParameters, url)
            }
        }
        client = ws
        try {
            // Notice a silently dead connection (no pong) instead of streaming into it.
            ws.connectionLostTimeout = CONNECTION_LOST_TIMEOUT_S
        } catch (_: Exception) {
        }
        TlsPinning.attachIfPinned(ws, url)
        ws.connect()
    }

    private fun openDump() {
        val dir = pcmDumpDir ?: return
        try {
            if (!dir.exists() && !dir.mkdirs()) {
                Log.w(TAG, "pcm dump mkdirs failed: ${dir.absolutePath}")
                return
            }
            val f = File(dir, "tts_dump_${System.currentTimeMillis()}.pcm")
            dumpStream = FileOutputStream(f)
            Log.i(TAG, "pcm dump -> ${f.absolutePath}")
        } catch (e: Exception) {
            Log.w(TAG, "pcm dump open failed: ${e.message}")
        }
    }

    private fun closeDump() {
        try {
            dumpStream?.flush()
            dumpStream?.close()
        } catch (_: Exception) {
        }
        dumpStream = null
    }

    fun sendPcm(pcm: ByteArray) {
        val c = client ?: return
        if (!open.get() || !c.isOpen) {
            // One line per outage, not one per 60 ms frame; the count goes into the close log.
            if (droppedPcm.getAndIncrement() == 0L) {
                Log.w(TAG, "PCM send dropped: media connection not open (serial=$debugSerial); further drops only counted")
            }
            return
        }
        // Always forward downlink PCM during OFFHOOK so the agent's tone detector can
        // hear in-band DTMF while it is playing audio (barge-in) and while it waits
        // for a key. VOICE_DOWNLINK should not carry our injected uplink audio.
        c.send(pcm)
    }

    /** Best-effort JSON control frame (ringing / call_end / local_menu_*). Queues if WS not open. */
    fun sendJson(obj: JSONObject) {
        val c = client
        if (c == null || !open.get() || !c.isOpen) {
            pendingJson.offer(obj)
            Log.i(
                TAG,
                "sendJson queued type=${obj.optString("type")} pending=${pendingJson.size} serial=$debugSerial",
            )
            return
        }
        try {
            c.send(obj.toString())
        } catch (e: Exception) {
            pendingJson.offer(obj)
            Log.w(TAG, "sendJson failed (queued): ${e.message}")
        }
    }

    private fun flushPending() {
        val c = client ?: return
        if (!open.get() || !c.isOpen) return
        while (true) {
            val o = pendingJson.poll() ?: break
            try {
                c.send(o.toString())
                Log.i(TAG, "sendJson flushed type=${o.optString("type")}")
            } catch (e: Exception) {
                pendingJson.offer(o)
                Log.w(TAG, "flushPending failed: ${e.message}")
                break
            }
        }
    }

    fun sendRinging(serial: String, callerId: String) {
        sendJson(
            JSONObject()
                .put("type", "ringing")
                .put("serial", serial)
                .put("caller_id", callerId),
        )
    }

    /** `call_end`; [disconnectCause] is Telecom's cause name (contract B), left out when unknown. */
    fun sendCallEnd(serial: String, callerId: String, disconnectCause: String? = null) {
        val end = JSONObject()
        for ((key, value) in callEndFields(serial, callerId, disconnectCause)) end.put(key, value)
        sendJson(end)
    }

    fun close() {
        closedLocally.set(true)
        open.set(false)
        closeDump()
        try {
            client?.close()
        } catch (_: Exception) {
        }
        client = null
    }

    companion object {
        private const val TAG = "BridgeClient"
        /** Seconds without a pong before the media connection counts as lost. */
        private const val CONNECTION_LOST_TIMEOUT_S = 10
        internal const val HELLO_DIRECTION_OUTBOUND = "outbound"
        internal const val HELLO_DIRECTION_INCOMING = "incoming"

        /**
         * Fields of the media `hello`. `direction` and `call_id` are always present.
         * Kept as a map so a unit test can read it: the SDK `JSONObject` is a stub.
         */
        internal fun mediaHelloFields(
            serial: String,
            callerId: String,
            sampleRate: Int,
            simCountry: String,
            simSubId: Int?,
            direction: String,
            callId: String,
            localMenu: Boolean,
            model: String,
            appVersion: String,
        ): LinkedHashMap<String, Any> {
            val hello = linkedMapOf<String, Any>(
                "type" to "hello",
                "serial" to serial,
                "caller_id" to callerId,
                "sample_rate" to sampleRate,
                "mode" to "SILENT_LOCAL",
                "sim_country" to simCountry,
                "play_tts_locally" to false,
                "local_menu" to localMenu,
                "model" to model,
                "app_version" to appVersion,
                "direction" to direction,
                "call_id" to callId,
            )
            if (simSubId != null) hello["sim_sub_id"] = simSubId
            return hello
        }

        /**
         * Fields of the media `call_end`. `disconnect_cause` (contract B: `LOCAL`, `REMOTE`,
         * `REJECTED`, `MISSED`, `BUSY`, `ERROR`, `OTHER`…) only when it is known.
         */
        internal fun callEndFields(serial: String, callerId: String, disconnectCause: String?): LinkedHashMap<String, Any> {
            val end = linkedMapOf<String, Any>(
                "type" to "call_end",
                "serial" to serial,
                "caller_id" to callerId,
            )
            if (!disconnectCause.isNullOrBlank()) end["disconnect_cause"] = disconnectCause
            return end
        }

        /** The media `hello`. `direction` and `call_id` are always present. */
        internal fun mediaHello(
            serial: String,
            callerId: String,
            sampleRate: Int,
            simCountry: String,
            simSubId: Int?,
            direction: String,
            callId: String,
            localMenu: Boolean,
            model: String,
            appVersion: String,
        ): JSONObject {
            val hello = JSONObject()
            for ((key, value) in mediaHelloFields(
                serial, callerId, sampleRate, simCountry, simSubId, direction, callId, localMenu, model, appVersion,
            )) {
                hello.put(key, value)
            }
            return hello
        }
    }
}
