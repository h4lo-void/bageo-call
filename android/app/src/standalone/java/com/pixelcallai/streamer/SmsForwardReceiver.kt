// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.telephony.SubscriptionManager
import android.util.Log

/** A received text, for [SmsForward]. Only Android can send this (BROADCAST_SMS). */
class SmsForwardReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        try {
            val parts = Telephony.Sms.Intents.getMessagesFromIntent(intent)?.filterNotNull().orEmpty()
            if (parts.isEmpty()) return
            val (from, text) = SmsForwardQueue.merge(
                parts.map { it.displayOriginatingAddress.orEmpty() to it.displayMessageBody.orEmpty() },
            )
            val subId = intent.getIntExtra(SubscriptionManager.EXTRA_SUBSCRIPTION_INDEX, intent.getIntExtra("subscription", -1))
            val sentMs = parts.first().timestampMillis
            val app = context.applicationContext
            // Files are read and written: not on the main thread.
            val pending = goAsync()
            Thread({
                try {
                    SmsForward.accept(app, from, text, sentMs, subId)
                } catch (e: Exception) {
                    Log.w("SmsForward", "text not queued: ${e.javaClass.simpleName}")
                } finally {
                    pending.finish()
                }
            }, "bageo-sms-received").start()
        } catch (e: Exception) {
            Log.w("SmsForward", "text not queued: ${e.javaClass.simpleName}")
        }
    }
}
