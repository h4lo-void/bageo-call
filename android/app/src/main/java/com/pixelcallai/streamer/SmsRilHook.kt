// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.BlockedNumberContract
import android.provider.Telephony
import android.telephony.SmsMessage
import dalvik.system.BaseDexClassLoader
import dalvik.system.DexFile
import de.robv.android.xposed.IXposedHookLoadPackage
import de.robv.android.xposed.XC_MethodHook
import de.robv.android.xposed.XposedBridge
import de.robv.android.xposed.XposedHelpers
import de.robv.android.xposed.callbacks.XC_LoadPackage
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.lang.reflect.Modifier
import java.util.Collections
import java.util.IdentityHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Takes each incoming text inside the phone app (`com.android.phone`) and puts it in the queue
 * the SMS forwarder on the computer reads: after the unlock where the text is handed to the
 * messages app, and before the first unlock where Android keeps it for later. Which methods
 * are hooked is worked out on the phone ([SmsHookPlan]); what was found is written to
 * [STATUS_NAME] next to the queue, so the console can say whether this phone forwards right away.
 */
class SmsRilHook : IXposedHookLoadPackage {
    override fun handleLoadPackage(lpparam: XC_LoadPackage.LoadPackageParam) {
        if (lpparam.packageName != PHONE_PACKAGE) return
        if (!installed.compareAndSet(false, true)) return
        try {
            install(lpparam.classLoader)
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: hook fail ${t.javaClass.simpleName}")
            writeStatus(null, emptyList(), "hook_failed")
        }
    }

    private fun install(loader: ClassLoader) {
        val base = XposedHelpers.findClass(BASE_CLASS, loader)
        val subclasses = subclassesOf(base, loader)
        val reflected = HashMap<Pair<String, SmsHookPlan.Method>, java.lang.reflect.Method>()
        val classes = (listOf(base) + subclasses).mapNotNull { c ->
            // A brand class whose own dependencies are missing cannot be read: left out.
            val declared = try {
                c.declaredMethods
            } catch (_: Throwable) {
                return@mapNotNull null
            }
            val methods = declared.map { m ->
                val shape = SmsHookPlan.Method(
                    m.name,
                    m.parameterTypes.map { it.name },
                    m.returnType.name,
                    Modifier.isStatic(m.modifiers),
                    Modifier.isAbstract(m.modifiers),
                )
                reflected[c.name to shape] = m
                shape
            }
            SmsHookPlan.Cls(c.name, methods, base = c == base)
        }
        val found = SmsHookPlan.plan(classes, Build.VERSION.SDK_INT)
        plan = found

        val hooked = ArrayList<String>()
        for (t in found.dispatch) {
            val m = reflected[t.cls to t.method] ?: continue
            if (hookOne(m, if (t.base) dispatchBase else dispatchOverride)) hooked.add("unlocked " + t.method.label(t.cls))
        }
        for (t in found.locked) {
            val m = reflected[t.cls to t.method] ?: continue
            if (hookOne(m, if (t.base) lockedBase else lockedOverride)) hooked.add("locked " + t.method.label(t.cls))
        }
        // The phone app's context exists once the handler is made: then the hook can ask the
        // phone's blocked numbers, which Android 10 and 11 do not pass to the before-unlock call.
        try {
            XposedBridge.hookAllConstructors(base, object : XC_MethodHook() {
                override fun afterHookedMethod(param: MethodHookParam) {
                    if (!probed.compareAndSet(false, true)) return
                    val ctx = param.args?.firstOrNull { it is Context } as? Context
                    Thread({ probeAndWrite(ctx, subclasses.map { it.name }) }, "SmsRilStatus").start()
                }
            })
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: constructor hook fail ${t.javaClass.simpleName}")
        }
        for (h in hooked) XposedBridge.log("SmsRil: hooked $h")
        XposedBridge.log(
            "SmsRil: dispatch hooks=${found.dispatch.size} locked hooks=${found.locked.size} " +
                "kind=${found.lockedKind.name.lowercase()} block=${if (found.blockInArgs) "args" else "check"} " +
                "subclasses=${subclasses.size} sdk=${Build.VERSION.SDK_INT}",
        )
        writeStatus(found, subclasses.map { it.name }, null)
    }

    private fun hookOne(m: java.lang.reflect.Method, hook: XC_MethodHook): Boolean = try {
        XposedBridge.hookMethod(m, hook)
        true
    } catch (t: Throwable) {
        XposedBridge.log("SmsRil: hook fail ${m.name} ${t.javaClass.simpleName}")
        false
    }

    // A brand class may override a method and call the one in InboundSmsHandler, or replace it.
    // The text is taken in the base method; only when an override returned without reaching it
    // is the text taken from the override, after it finished.
    private val dispatchDepth = ThreadLocal.withInitial { IntArray(2) }
    private val lockedDepth = ThreadLocal.withInitial { IntArray(2) }

    private val dispatchBase = object : XC_MethodHook() {
        override fun beforeHookedMethod(param: MethodHookParam) {
            dispatchDepth.get()[1] = 1
            capture(param.args, checkBlocked = false)
        }
    }

    private val dispatchOverride = object : XC_MethodHook() {
        override fun beforeHookedMethod(param: MethodHookParam) {
            val d = dispatchDepth.get()
            if (d[0]++ == 0) d[1] = 0
        }

        override fun afterHookedMethod(param: MethodHookParam) {
            val d = dispatchDepth.get()
            d[0] = (d[0] - 1).coerceAtLeast(0)
            if (d[0] == 0 && d[1] == 0 && !param.hasThrowable()) capture(param.args, checkBlocked = true)
        }
    }

    private val lockedBase = object : XC_MethodHook() {
        override fun afterHookedMethod(param: MethodHookParam) {
            lockedDepth.get()[1] = 1
            takeLocked(param)
        }
    }

    private val lockedOverride = object : XC_MethodHook() {
        override fun beforeHookedMethod(param: MethodHookParam) {
            val d = lockedDepth.get()
            if (d[0]++ == 0) d[1] = 0
        }

        override fun afterHookedMethod(param: MethodHookParam) {
            val d = lockedDepth.get()
            d[0] = (d[0] - 1).coerceAtLeast(0)
            if (d[0] == 0 && d[1] == 0 && !param.hasThrowable()) takeLocked(param)
        }
    }

    /** Before the first unlock: the text waits in the raw table; take it once no filter took it. */
    private fun takeLocked(param: XC_MethodHook.MethodHookParam) {
        val p = plan ?: return
        try {
            val kept = SmsHookPlan.kept(p.lockedKind, param.args, param.result, p.blockInArgs) ?: return
            val tracker = param.args?.firstOrNull { it != null && SmsHookPlan.isTracker(it.javaClass.name) }
            val format = tracker?.let { call(it, "getFormat") as? String }
            val sub = tracker?.let { call(it, "getSubId") as? Int } ?: -1
            val text = decode(kept.pdus, format) ?: return
            if (kept.blocked == null) {
                // Android 10 and 11: the call does not say. Ask the phone's blocked numbers as
                // Android does after the unlock; when that cannot be read, the text waits for
                // the unlock instead of maybe passing on a blocked sender.
                val shown = tracker?.let { call(it, "getDisplayAddress") as? String }?.takeIf { it.isNotBlank() } ?: text.addr
                when (blockedNumber(currentApp(), shown)) {
                    false -> {}
                    true -> return
                    null -> {
                        XposedBridge.log("SmsRil: locked text waits for the unlock: blocked numbers not readable")
                        return
                    }
                }
            }
            if (BuildConfig.STANDALONE) {
                handToApp(kept.pdus, format, sub)
            } else {
                drop(text, SmsCapture.pduKey(kept.pdus), sub, held = true)
            }
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: locked fail ${t.javaClass.simpleName}")
        }
    }

    /**
     * The phone-only app gets texts from Android itself, but not before the first unlock: the
     * text goes to it in the same broadcast Android sends later. It knows both by their parts,
     * and takes neither while its owner has forwarding off.
     */
    private fun handToApp(pdus: Array<*>, format: String?, sub: Int) {
        val app = currentApp() ?: return
        val parts = pdus.filterIsInstance<ByteArray>().toTypedArray()
        val intent = Intent(Telephony.Sms.Intents.SMS_RECEIVED_ACTION)
            .setClassName(BuildConfig.APPLICATION_ID, APP_RECEIVER)
            .addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
            .putExtra("pdus", parts as java.io.Serializable)
        if (format != null) intent.putExtra("format", format)
        if (sub >= 0) intent.putExtra("android.telephony.extra.SUBSCRIPTION_INDEX", sub)
        app.sendBroadcast(intent, android.Manifest.permission.RECEIVE_SMS)
        XposedBridge.log("SmsRil: locked text handed to the app")
    }

    private fun call(obj: Any, name: String): Any? = try {
        XposedHelpers.callMethod(obj, name)
    } catch (_: Throwable) {
        null
    }

    private fun capture(args: Array<Any?>?, checkBlocked: Boolean) {
        // The phone-only app gets these from Android, and nothing reads the queue there.
        if (args == null || BuildConfig.STANDALONE) return
        try {
            val intent = args.firstOrNull { it is Intent } as Intent?
            val got: Triple<Array<*>, String?, Int> = when {
                intent != null -> {
                    val pdus = intent.getSerializableExtra("pdus") as? Array<*> ?: return
                    Triple(pdus, intent.getStringExtra("format"), subIdOf(intent))
                }
                args.any { it is Array<*> && it.isNotEmpty() && it.all { p -> p is ByteArray } } -> {
                    // dispatchSmsDeliveryIntent(pdus, format, destPort, receiver, isClass0[, subId][, messageId])
                    val pdus = args.first { it is Array<*> && it.isNotEmpty() && it.all { p -> p is ByteArray } } as Array<*>
                    val ints = args.filterIsInstance<Int>()
                    if (ints.isNotEmpty() && ints[0] != SmsCapture.NO_PORT) return
                    Triple(pdus, args.firstOrNull { it is String } as String?, ints.getOrNull(1) ?: -1)
                }
                else -> trackerParts(args.firstOrNull { it != null && SmsHookPlan.isTracker(it.javaClass.name) } ?: return)
            } ?: return
            val text = decode(got.first, got.second) ?: return
            if (checkBlocked && blockedNumber(currentApp(), text.addr) == true) return
            drop(text, SmsCapture.pduKey(got.first), got.third, held = false)
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: capture fail ${t.javaClass.simpleName}")
        }
    }

    private fun trackerParts(tracker: Any): Triple<Array<*>, String?, Int>? {
        // One part of a longer message: the assembled message is captured when it is
        // dispatched, and the inbox holds it whole. A part alone would go out as a
        // text of its own and then again as the full message.
        val parts = call(tracker, "getMessageCount") as? Int ?: 1
        if (parts > 1) return null
        val pdus = call(tracker, "getPdus") as? Array<*> ?: return null
        return Triple(pdus, call(tracker, "getFormat") as? String, call(tracker, "getSubId") as? Int ?: -1)
    }

    /** The SIM (subscription id) the framework tied the message to, or -1. */
    private fun subIdOf(intent: Intent): Int {
        for (key in arrayOf("android.telephony.extra.SUBSCRIPTION_INDEX", "subscription")) {
            val v = intent.getIntExtra(key, -1)
            if (v >= 0) return v
        }
        return -1
    }

    private class Text(val addr: String, val body: String, val ts: Long)

    private fun decode(pdus: Array<*>, format: String?): Text? {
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
            if (msg.isStatusReportMessage) return null
            if (addr.isNullOrBlank()) addr = msg.displayOriginatingAddress
            val part = msg.displayMessageBody ?: msg.messageBody
            if (!part.isNullOrEmpty()) body.append(part)
            // The sent time as the messages app writes it (date_sent): the first part's stamp.
            if (ts <= 0L) ts = msg.timestampMillis
        }
        if (addr.isNullOrBlank() || body.isEmpty()) return null
        // The messages app turns form feeds into line breaks; the text must read the same here.
        return Text(addr, SmsCapture.messageText(body.toString()), ts.coerceAtLeast(0L))
    }

    /**
     * Queue one text unless it was queued before. [held]: taken before the first unlock, so
     * Android dispatches it once more when the phone is unlocked (maybe weeks later); that
     * dispatch finds the mark and settles it instead of queueing the text a second time.
     */
    private fun drop(text: Text, pduKey: String, sub: Int, held: Boolean) {
        try {
            val cache = cacheDir()
            val dir = File(cache, SmsCapture.QUEUE_NAME)
            if (!dir.exists() && !dir.mkdirs()) {
                XposedBridge.log("SmsRil: drop fail: cannot make the queue folder")
                return
            }
            SmsCapture.queueProblem(dir)?.let {
                XposedBridge.log("SmsRil: drop fail: $it")
                return
            }
            val id = SmsCapture.queueId(pduKey)
            val seen = SmsCapture.Seen(File(cache, SmsCapture.SEEN_NAME))
            if (seen.has(id)) {
                if (!held) {
                    try {
                        seen.settle(id, System.currentTimeMillis())
                    } catch (_: Throwable) {
                    }
                }
                return
            }
            val out = File(dir, "$id.json")
            if (out.exists()) return
            val json = JSONObject()
                .put("v", 1)
                .put("addr", text.addr)
                .put("body", text.body)
            // Without the stamp the forwarder matches this text to no other copy.
            if (text.ts > 0L) json.put("ts", text.ts)
            if (sub >= 0) json.put("sub", sub)
            val raw = json.toString()
            val tmp = File(dir, "$id.json.tmp")
            tmp.writeText(raw, Charsets.UTF_8)
            if (!tmp.renameTo(out)) {
                out.writeText(raw, Charsets.UTF_8)
                tmp.delete()
            }
            try {
                seen.mark(id, System.currentTimeMillis(), held)
            } catch (_: Throwable) {
            }
            XposedBridge.log("SmsRil: drop len=${text.body.length}")
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: drop fail ${t.javaClass.simpleName}")
        }
    }

    /**
     * Whether the phone's own blocked numbers hold [number]; null when that cannot be read.
     * Asks the provider directly: Android's BlockChecker answers "not blocked" on an error.
     */
    private fun blockedNumber(ctx: Context?, number: String): Boolean? {
        if (ctx == null || number.isBlank()) return null
        try {
            val sys = Class.forName("android.provider.BlockedNumberContract\$SystemContract")
            val m = sys.getMethod("shouldSystemBlockNumber", Context::class.java, String::class.java, Bundle::class.java)
            when (val r = m.invoke(null, ctx, number, Bundle())) {
                is Boolean -> return r
                is Int -> return r != 0
            }
        } catch (_: Throwable) {
        }
        return try {
            BlockedNumberContract.isBlocked(ctx, number)
        } catch (_: Throwable) {
            null
        }
    }

    private fun probeAndWrite(ctx: Context?, subclasses: List<String>) {
        val p = plan ?: return
        if (p.lockedKind == SmsHookPlan.Locked.NONE || p.blockInArgs) return
        // A number no one has, only to see whether the blocked numbers can be read now.
        blockCheck = blockedNumber(ctx ?: currentApp(), PROBE_NUMBER) != null
        writeStatus(p, subclasses, null)
    }

    private fun cacheDir(): File {
        currentApp()?.let { return it.createDeviceProtectedStorageContext().cacheDir }
        return File(DE_CACHE)
    }

    /** What the hook found, for the forwarder on the computer: no text, no number, no name. */
    private fun writeStatus(p: SmsHookPlan.Plan?, subclasses: List<String>, failure: String?) {
        try {
            val cache = cacheDir()
            if (!cache.exists()) cache.mkdirs()
            val queueProblem = queueProblem(File(cache, SmsCapture.QUEUE_NAME))
            val (state, reason) = when {
                p == null -> SmsHookPlan.State.OFF to (failure ?: "hook_failed")
                else -> SmsHookPlan.state(p, queueProblem == null, blockCheck)
            }
            val json = JSONObject()
                .put("v", 1)
                .put("at", System.currentTimeMillis())
                .put("boot_ms", System.currentTimeMillis() - SystemClock.elapsedRealtime())
                .put("state", state.wire)
                .put("reason", reason)
                .put("sdk", Build.VERSION.SDK_INT)
                .put("release", Build.VERSION.RELEASE ?: "")
                .put("manufacturer", Build.MANUFACTURER ?: "")
                .put("brand", Build.BRAND ?: "")
                .put("model", Build.MODEL ?: "")
                .put("rom", romName())
                .put("chip", prop("ro.soc.manufacturer").ifEmpty { prop("ro.board.platform") })
                .put("subclasses", JSONArray(subclasses))
            if (p != null) {
                json.put("unlocked", JSONArray(p.dispatch.map { it.method.label(it.cls) }))
                    .put("locked", JSONArray(p.locked.map { it.method.label(it.cls) }))
                    .put("locked_kind", p.lockedKind.name.lowercase())
                    .put("block", if (p.blockInArgs) "args" else when (blockCheck) { true -> "check"; false -> "unreadable"; null -> "untested" })
                    .put("overrides", JSONArray(p.overrides))
            }
            json.put("queue", queueProblem ?: "ok")
            val out = File(cache, STATUS_NAME)
            val tmp = File(cache, "$STATUS_NAME.tmp")
            tmp.writeText(json.toString(), Charsets.UTF_8)
            if (!tmp.renameTo(out)) {
                out.writeText(json.toString(), Charsets.UTF_8)
                tmp.delete()
            }
            XposedBridge.log("SmsRil: status state=${state.wire} reason=$reason")
        } catch (t: Throwable) {
            XposedBridge.log("SmsRil: status fail ${t.javaClass.simpleName}")
        }
    }

    /** Null when a text can be written to the queue folder; makes it when it is missing. */
    private fun queueProblem(dir: File): String? {
        if (!dir.exists() && !dir.mkdirs()) return "cannot make the queue folder"
        SmsCapture.queueProblem(dir)?.let { return it }
        return try {
            val probe = File(dir, ".probe")
            probe.writeText("")
            probe.delete()
            null
        } catch (_: Throwable) {
            SmsCapture.QUEUE_NOT_WRITABLE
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

    private fun prop(name: String): String = try {
        val sp = Class.forName("android.os.SystemProperties")
        (sp.getMethod("get", String::class.java).invoke(null, name) as? String)?.trim() ?: ""
    } catch (_: Throwable) {
        ""
    }

    /** The brand system the phone runs, for the owner and for bug reports. */
    private fun romName(): String {
        for ((key, name) in ROM_PROPS) {
            val v = prop(key)
            if (v.isNotEmpty()) return "$name $v"
        }
        return "android"
    }

    /**
     * Classes that extend InboundSmsHandler: every class named like one in the dex files of the
     * phone app's class loaders (and, on Android 10, of the telephony jars on the boot class
     * path), plus the AOSP ones by name.
     */
    private fun subclassesOf(base: Class<*>, loader: ClassLoader): List<Class<*>> {
        val names = LinkedHashSet<String>()
        val seen = Collections.newSetFromMap(IdentityHashMap<ClassLoader, Boolean>())
        fun walk(cl: ClassLoader?) {
            if (cl == null || !seen.add(cl)) return
            if (cl is BaseDexClassLoader) {
                try {
                    val pathList = field(cl, "pathList")
                    val elements = pathList?.let { field(it, "dexElements") } as? Array<*>
                    elements?.forEach { e -> (e?.let { field(it, "dexFile") } as? DexFile)?.let { addNames(it, names) } }
                } catch (_: Throwable) {
                }
                for (f in arrayOf("sharedLibraryLoaders", "sharedLibraryLoadersAfter")) {
                    val shared = try {
                        field(cl, f)
                    } catch (_: Throwable) {
                        null
                    }
                    (shared as? Array<*>)?.forEach { walk(it as? ClassLoader) }
                }
            }
            walk(cl.parent)
        }
        walk(loader)
        walk(base.classLoader)
        if (base.classLoader == null || base.classLoader?.javaClass?.name == "java.lang.BootClassLoader") {
            for (jar in (System.getenv("BOOTCLASSPATH") ?: "").split(':')) {
                if (!jar.contains("telephony", ignoreCase = true)) continue
                try {
                    @Suppress("DEPRECATION")
                    val dex = DexFile(jar)
                    addNames(dex, names)
                    dex.close()
                } catch (_: Throwable) {
                }
            }
        }
        names.addAll(KNOWN_SUBCLASSES)
        val out = ArrayList<Class<*>>()
        for (n in names) {
            if (n == base.name) continue
            val c = try {
                Class.forName(n, false, loader)
            } catch (_: Throwable) {
                continue
            }
            if (c != base && base.isAssignableFrom(c) && c !in out) out.add(c)
        }
        return out
    }

    @Suppress("DEPRECATION")
    private fun addNames(dex: DexFile, names: MutableSet<String>) {
        val e = dex.entries()
        while (e.hasMoreElements()) {
            val n = e.nextElement()
            if (n.contains("InboundSms") && !n.contains('$')) names.add(n)
        }
    }

    private fun field(obj: Any, name: String): Any? {
        var c: Class<*>? = obj.javaClass
        while (c != null) {
            try {
                val f = c.getDeclaredField(name)
                f.isAccessible = true
                return f.get(obj)
            } catch (_: NoSuchFieldException) {
                c = c.superclass
            }
        }
        return null
    }

    private companion object {
        const val PHONE_PACKAGE = "com.android.phone"
        const val BASE_CLASS = "com.android.internal.telephony.InboundSmsHandler"
        const val STATUS_NAME = "pixel-sms-hook.json"
        const val APP_RECEIVER = "com.pixelcallai.streamer.SmsForwardReceiver"
        const val DE_CACHE = "/data/user_de/0/com.android.phone/cache"
        const val PROBE_NUMBER = "+15550000000"
        val KNOWN_SUBCLASSES = listOf(
            "com.android.internal.telephony.gsm.GsmInboundSmsHandler",
            "com.android.internal.telephony.cdma.CdmaInboundSmsHandler",
        )
        val ROM_PROPS = listOf(
            "ro.mi.os.version.name" to "hyperos",
            "ro.miui.ui.version.name" to "miui",
            "ro.build.version.oplusrom" to "coloros",
            "ro.vivo.os.version" to "originos",
            "ro.build.version.magic" to "magicos",
            "ro.build.version.emui" to "emui",
            "ro.build.version.oneui" to "oneui",
        )

        val installed = AtomicBoolean(false)
        val probed = AtomicBoolean(false)

        @Volatile
        var plan: SmsHookPlan.Plan? = null

        @Volatile
        var blockCheck: Boolean? = null
    }
}
