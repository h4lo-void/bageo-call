// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

/**
 * Where [SmsRilHook] takes an incoming text on this phone, worked out from the methods the
 * phone's `InboundSmsHandler` and its brand subclasses (Gsm, Cdma, Mtk, Miui, Oplus …) declare.
 * Neither Android nor Xposed is needed here, so every Android version and brand can be tested
 * with the shapes of its methods.
 *
 * Methods are found by name first and by the shape of their parameters next, never by one exact
 * signature: a security update that adds one parameter must not turn the hook off.
 */
internal object SmsHookPlan {
    const val PDUS = "[[B"
    const val INTENT = "android.content.Intent"
    const val STRING = "java.lang.String"
    const val BOOLEAN = "boolean"
    const val INT = "int"
    const val VOID = "void"

    /** One declared method. [params] and [ret] are `Class.getName()` names (`[[B` is `byte[][]`). */
    data class Method(
        val name: String,
        val params: List<String>,
        val ret: String,
        val isStatic: Boolean = false,
        val isAbstract: Boolean = false,
    ) {
        val booleans: Int get() = params.count { it == BOOLEAN }
        val hasPdus: Boolean get() = PDUS in params
        val hasTracker: Boolean get() = params.any { isTracker(it) }

        /** `name(n)` with the number of parameters: what the status file lists. */
        fun label(owner: String): String = "${owner.substringAfterLast('.')}.$name(${params.size})"
    }

    /** One class: `InboundSmsHandler` itself ([base]) or a class that extends it. */
    data class Cls(val name: String, val methods: List<Method>, val base: Boolean = false)

    /** A method to hook. [base]: declared in `InboundSmsHandler`; false: a brand class overrides it. */
    data class Target(val cls: String, val method: Method, val base: Boolean)

    /** Which of the before-unlock methods was found: the arguments mean different things. */
    enum class Locked { FILTER, USER_LOCKED, NONE }

    enum class State(val wire: String) { LIVE("live"), UNLOCKED("unlocked"), OFF("off") }

    data class Plan(
        val dispatch: List<Target>,
        val locked: List<Target>,
        val lockedKind: Locked,
        /** The before-unlock call itself says whether the sender is blocked (Android 12 and later). */
        val blockInArgs: Boolean,
        val overrides: List<String>,
    )

    fun isTracker(type: String): Boolean = type.substringAfterLast('.').substringAfterLast('$').endsWith("InboundSmsTracker")

    /**
     * Which methods to hook, for the classes of this phone ([classes]: the base first or anywhere,
     * marked [Cls.base]) on Android API level [sdk].
     *
     * After the unlock: `dispatchIntent`, else `dispatchSmsDeliveryIntent`, else a method shaped
     * like it (no result, the parts and their format), else `processMessagePart`.
     * Before the first unlock: `filterSms`, else a method shaped like it (true or false, the parts,
     * the tracker, the port and at least one flag), else `processMessagePartWithUserLocked`.
     */
    fun plan(classes: List<Cls>, sdk: Int): Plan {
        val dispatch = pick(classes) { it.name == "dispatchIntent" && INTENT in it.params }
            .ifEmpty { pick(classes) { it.name == "dispatchSmsDeliveryIntent" && it.hasPdus } }
            .ifEmpty { pick(classes) { it.ret == VOID && it.hasPdus && STRING in it.params && !it.hasTracker && it.name.startsWith("dispatch") } }
            .ifEmpty { pick(classes) { it.name == "processMessagePart" && it.hasTracker && it.ret == BOOLEAN } }
        var kind = Locked.FILTER
        var locked = pick(classes) { it.name == "filterSms" && isFilterShape(it) }
        if (locked.isEmpty()) {
            locked = pick(classes) { !it.name.startsWith("processMessagePart") && !it.name.startsWith("dispatch") && isFilterShape(it) && it.hasTracker }
        }
        if (locked.isEmpty()) {
            kind = Locked.USER_LOCKED
            locked = pick(classes) { it.name == "processMessagePartWithUserLocked" && it.hasPdus && it.ret == BOOLEAN }
        }
        if (locked.isEmpty()) kind = Locked.NONE
        // Android 10 has no block flag, Android 11 passes false before the unlock whatever the
        // sender: only from Android 12 on does the flag say it. Before that the hook asks itself.
        val blockInArgs = sdk >= 31 && when (kind) {
            Locked.FILTER -> locked.any { it.method.booleans >= 2 }
            Locked.USER_LOCKED -> locked.any { it.method.booleans >= 1 }
            Locked.NONE -> false
        }
        val overrides = (dispatch + locked).filter { !it.base }.map { it.method.label(it.cls) }.distinct()
        return Plan(dispatch, locked, kind, blockInArgs, overrides)
    }

    private fun isFilterShape(m: Method): Boolean =
        m.ret == BOOLEAN && m.hasPdus && INT in m.params && m.booleans >= 1

    /**
     * The methods that match, in the base class and in every subclass that declares one of the
     * same name and shape (an override). Abstract ones cannot run and are left out.
     */
    private fun pick(classes: List<Cls>, match: (Method) -> Boolean): List<Target> {
        val out = ArrayList<Target>()
        for (c in classes.sortedByDescending { it.base }) {
            for (m in c.methods) {
                if (!m.isAbstract && match(m)) out.add(Target(c.name, m, c.base))
            }
        }
        return out
    }

    /**
     * What the owner is told: [State.LIVE] when texts are taken also before the first unlock,
     * [State.UNLOCKED] when only after it, [State.OFF] when the hook takes none; and one reason.
     * [queueOk]: the queue folder can be written. [blockCheck]: when the call does not say it,
     * whether the hook's own look at the phone's blocked numbers works (null: not tried yet).
     */
    fun state(plan: Plan, queueOk: Boolean, blockCheck: Boolean?): Pair<State, String> = when {
        plan.dispatch.isEmpty() && plan.locked.isEmpty() -> State.OFF to "no_hook_point"
        !queueOk -> State.OFF to "queue"
        plan.lockedKind == Locked.NONE -> State.UNLOCKED to "no_locked_hook"
        !plan.blockInArgs && blockCheck != true -> State.UNLOCKED to "block_unknown"
        else -> State.LIVE to "ok"
    }

    /** A text the phone keeps for after the unlock: its parts, and whether the call said the sender is blocked. */
    class Kept(val pdus: Array<ByteArray>, val blocked: Boolean?)

    /**
     * Read one finished call of a before-unlock method of [kind]; null when it is not a regular
     * text kept for after the unlock (a filter took it, a data text or WAP push, the phone is
     * unlocked, or the call says the sender is blocked).
     *
     * `filterSms(pdus, destPort, tracker, receiver, userUnlocked[, block][, filters])` and
     * `processMessagePartWithUserLocked(tracker, pdus, destPort, receiver[, block])` both return
     * false when no filter took the text: it then waits in the raw table for the unlock.
     * [blockInArgs]: the flag after `userUnlocked` (or the only one) is the block decision.
     */
    fun kept(kind: Locked, args: Array<Any?>?, result: Any?, blockInArgs: Boolean): Kept? {
        if (args == null || result != false || kind == Locked.NONE) return null
        var pdus: Array<ByteArray>? = null
        var port: Int? = null
        val flags = ArrayList<Boolean>(2)
        for (a in args) {
            when (a) {
                is Array<*> -> if (pdus == null && a.isNotEmpty() && a.all { it is ByteArray }) {
                    pdus = Array(a.size) { a[it] as ByteArray }
                }
                is Int -> if (port == null) port = a
                is Boolean -> flags.add(a)
            }
        }
        if (pdus == null || port != SmsCapture.NO_PORT) return null
        val blockAt = when (kind) {
            Locked.FILTER -> {
                if (flags.isEmpty() || flags[0]) return null
                1
            }
            else -> 0
        }
        val blocked = if (blockInArgs) flags.getOrNull(blockAt) else null
        if (blocked == true) return null
        return Kept(pdus, blocked)
    }
}
