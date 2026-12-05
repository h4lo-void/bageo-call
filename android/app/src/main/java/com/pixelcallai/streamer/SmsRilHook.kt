// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.Application
import android.content.Intent
import android.telephony.SmsMessage
import de.robv.android.xposed.IXposedHookLoadPackage
import de.robv.android.xposed.XC_MethodHook
import de.robv.android.xposed.XposedBridge
import de.robv.android.xposed.XposedHelpers
import de.robv.android.xposed.callbacks.XC_LoadPackage
import org.json.JSONObject
import java.io.File

class SmsRilHook : IXposedHookLoadPackage {
    override fun handleLoadPackage(lpparam: XC_LoadPackage.LoadPackageParam) {
        if (lpparam.packageName != "com.android.phone") return
        try {
            val cls = XposedHelpers.findClass(
                "com.android.internal.telephony.InboundSmsHandler",
                lpparam.classLoader,
            )
            val hook = object : XC_MethodHook() {
                override fun beforeHookedMethod(param: MethodHookParam) {
                    capture(param.args)
                }
            }
            val n = XposedBridge.hookAllMethods(cls, "dispatchIntent", hook).size
            XposedBridge.log("SmsRil: dispatchIntent hooks=$n")
            if (n == 0) {
                val n2 = XposedBridge.hookAllMethods(cls, "processMessagePart", hook).size
                XposedBridge.log("SmsRil: processMessagePart hooks=$n2")
            }
            // Before the first unlock nothing is dispatched: the text waits in the raw table
            // until then. Take it once the filters let it through; the dispatch after the
            // unlock finds it already queued.
            val locked = object : XC_MethodHook() {
                override fun afterHookedMethod(param: MethodHookParam) {
                    val pdus = SmsCapture.keptWhileLocked(param.args, param.result) ?: return
                    captureLocked(param.args, pdus)
                }
            }
            val n3 = XposedBridge.hookAllMethods(cls, "filterSms", locked).size
            XposedBridge.log("SmsRil: filterSms hooks=$n3")
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: hook fail ${t.javaClass.simpleName}")
        }
    }

    private fun captureLocked(args: Array<Any?>, pdus: Array<ByteArray>) {
        try {
            val tracker = args.firstOrNull { it != null && it.javaClass.name.contains("InboundSmsTracker") }
            val format = tracker?.let {
                try {
                    XposedHelpers.callMethod(it, "getFormat") as? String
                } catch (_: Throwable) {
                    null
                }
            }
            val sub = tracker?.let {
                try {
                    XposedHelpers.callMethod(it, "getSubId") as? Int
                } catch (_: Throwable) {
                    null
                }
            } ?: -1
            decode(pdus, format, sub)
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: locked fail ${t.javaClass.simpleName}")
        }
    }

    private fun capture(args: Array<Any?>?) {
        if (args == null) return
        for (arg in args) {
            if (arg is Intent) {
                captureIntent(arg)
                return
            }
        }
        for (arg in args) {
            if (arg != null && arg.javaClass.name.contains("InboundSmsTracker")) {
                captureTracker(arg)
                return
            }
        }
    }

    private fun captureIntent(intent: Intent) {
        val pdus = intent.getSerializableExtra("pdus") as? Array<*> ?: return
        val format = intent.getStringExtra("format")
        decode(pdus, format, subIdOf(intent))
    }

    private fun captureTracker(tracker: Any) {
        try {
            // One part of a longer message: the assembled message is captured when it is
            // dispatched, and the inbox holds it whole. A part alone would go out as a
            // text of its own and then again as the full message.
            val parts = try {
                XposedHelpers.callMethod(tracker, "getMessageCount") as? Int ?: 1
            } catch (_: Throwable) {
                1
            }
            if (parts > 1) return
            val sub = try {
                XposedHelpers.callMethod(tracker, "getSubId") as? Int ?: -1
            } catch (_: Throwable) {
                -1
            }
            val pdus = XposedHelpers.callMethod(tracker, "getPdus") as? Array<*> ?: return
            val format = XposedHelpers.callMethod(tracker, "getFormat") as? String
            decode(pdus, format, sub)
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: tracker fail ${t.javaClass.simpleName}")
        }
    }

    /** The SIM (subscription id) the framework tied the message to, or -1. */
    private fun subIdOf(intent: Intent): Int {
        for (key in arrayOf("android.telephony.extra.SUBSCRIPTION_INDEX", "subscription")) {
            val v = intent.getIntExtra(key, -1)
            if (v >= 0) return v
        }
        return -1
    }

    private fun decode(pdus: Array<*>, format: String?, sub: Int) {
        val body = StringBuilder()
        var addr: String? = null
        var ts = 0L
        for (p in pdus) {
            val bytes = p as? ByteArray ?: continue
            val msg = try {
                if (format != null) SmsMessage.createFromPdu(bytes, format)
                else @Suppress("DEPRECATION") SmsMessage.createFromPdu(bytes)
            } catch (_: Throwable) {
                null
            } ?: continue
            if (msg.isStatusReportMessage) return
            if (addr.isNullOrBlank()) addr = msg.displayOriginatingAddress
            val part = msg.displayMessageBody ?: msg.messageBody
            if (!part.isNullOrEmpty()) body.append(part)
            if (msg.timestampMillis > ts) ts = msg.timestampMillis
        }
        if (addr.isNullOrBlank() || body.isEmpty()) return
        drop(addr, body.toString(), if (ts > 0L) ts else System.currentTimeMillis(), SmsCapture.pduKey(pdus), sub)
    }

    private fun drop(addr: String, body: String, ts: Long, pduKey: String, sub: Int) {
        try {
            val app = currentApp() ?: return
            val cache = app.createDeviceProtectedStorageContext().cacheDir
            val dir = File(cache, "pixel-sms-push")
            if (!dir.exists() && !dir.mkdirs()) {
                XposedBridge.log("SmsRil: drop fail: cannot make the queue folder")
                return
            }
            SmsCapture.queueProblem(dir)?.let {
                XposedBridge.log("SmsRil: drop fail: $it")
                return
            }
            val id = SmsCapture.queueId(pduKey)
            val seen = SmsCapture.Seen(File(cache, "pixel-sms-seen"))
            if (seen.has(id)) return
            val out = File(dir, "$id.json")
            if (out.exists()) return
            val json = JSONObject()
                .put("v", 1)
                .put("addr", addr)
                .put("body", body)
                .put("ts", ts)
            if (sub >= 0) json.put("sub", sub)
            val text = json.toString()
            val tmp = File(dir, "$id.json.tmp")
            tmp.writeText(text, Charsets.UTF_8)
            if (!tmp.renameTo(out)) {
                out.writeText(text, Charsets.UTF_8)
                tmp.delete()
            }
            try {
                seen.mark(id, System.currentTimeMillis())
            } catch (_: Throwable) {
            }
            XposedBridge.log("SmsRil: drop len=${body.length}")
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: drop fail ${t.javaClass.simpleName}")
        }
    }

    private fun currentApp(): Application? {
        return try {
            val at = XposedHelpers.findClass("android.app.ActivityThread", null)
            XposedHelpers.callStaticMethod(at, "currentApplication") as? Application
        } catch (_: Throwable) {
            null
        }
    }
}
