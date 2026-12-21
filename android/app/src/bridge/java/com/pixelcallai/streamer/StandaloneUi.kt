// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

package com.pixelcallai.streamer

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.webkit.JavascriptInterface

/**
 * No-op stub for the `bridge` flavor; the full hybrid UI implementation lives in
 * `src/standalone/java/.../StandaloneUi.kt`.
 */
@Suppress("UNUSED_PARAMETER")
class StandaloneUi(private val activity: Activity) {
    fun onCreate(savedInstanceState: Bundle?) {}
    fun onNewIntent(intent: Intent) {}
    fun onConfigurationChanged() {}
    fun onStart() {}
    fun onStop() {}
    fun onResume() {}
    fun onPause() {}
    fun onDestroy() {}
    fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {}
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {}
    fun onBackPressed(): Boolean = false

    @Suppress("unused")
    inner class MobileAppJsBridge {
        /** A web address (calendar, update page) opened in the phone's browser. */
        @JavascriptInterface
        fun openExternal(url: String) {
            // Only Bageo's release pages and the web calendars; anything else is dropped quietly.
            val safe = ExternalLinkRules.allowed(url) ?: return
            activity.runOnUiThread {
                try {
                    activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(safe)))
                } catch (e: Exception) {
                    Log.w(TAG, "openExternal failed: ${e.message}")
                }
            }
        }

        /** Current Android app version name (`BuildConfig.VERSION_NAME`). */
        @JavascriptInterface
        fun appVersion(): String = BuildConfig.VERSION_NAME
    }

    companion object {
        const val ENABLED = false
        fun wrapContext(base: Context): Context = base

        private const val TAG = "StandaloneUi"
    }
}
