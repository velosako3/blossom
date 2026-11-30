// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import androidx.compose.ui.window.ComposeUIViewController
import io.ktor.http.Url
import kotlinx.coroutines.launch
import platform.Foundation.dateWithTimeIntervalSinceNow
import platform.UIKit.UIAccessibilityIsReduceMotionEnabled
import platform.UIKit.UIViewController

private val graph by lazy { createIosGraph() }

/** The iOS app's root view controller, created by iosApp's Swift entry point. */
@Suppress("unused", "FunctionName") // called from Swift
fun MainViewController(): UIViewController = ComposeUIViewController { App(graph = graph, reduceMotion = UIAccessibilityIsReduceMotionEnabled()) }

/**
 * A URL the app was opened with (Swift's onOpenURL): `blossom://pair?d=…` from a pairing QR, `blossom://import?u=<link>`
 * from the share extension, or a link blossom can import (the app opens Import with it, as Android's share target does).
 */
@Suppress("unused") // called from Swift
fun handleOpenUrl(url: String) {
    // A pairing QR read by the Camera app: pair with that device (Settings → Sync shows the result).
    if (url.startsWith("blossom://pair")) { graph.sync?.pairWith(url); return }
    val link = if (url.startsWith("blossom://import")) Url(url).parameters["u"] else url
    if (!link.isNullOrBlank()) graph.pendingImport.value = link
}

private const val SYNC_TASK = "io.github.velosako3.blossom.sync"

/**
 * Background sync, like Android's hourly worker: iOS wakes blossom now and then (its own schedule, at most about
 * hourly) and the library syncs. Registered from Swift at launch, before the first scene appears.
 */
@Suppress("unused") // called from Swift
fun registerBackgroundSync() {
    platform.BackgroundTasks.BGTaskScheduler.sharedScheduler.registerForTaskWithIdentifier(SYNC_TASK, usingQueue = null) { task ->
        val refresh = task as? platform.BackgroundTasks.BGAppRefreshTask ?: return@registerForTaskWithIdentifier
        scheduleBackgroundSync()
        val job = graph.scope.launch {
            runCatching { graph.sync?.syncAll() }
            refresh.setTaskCompletedWithSuccess(true)
        }
        refresh.expirationHandler = { job.cancel(); refresh.setTaskCompletedWithSuccess(false) }
    }
    scheduleBackgroundSync()
}

@OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
private fun scheduleBackgroundSync() {
    val request = platform.BackgroundTasks.BGAppRefreshTaskRequest(SYNC_TASK)
    request.earliestBeginDate = platform.Foundation.NSDate.dateWithTimeIntervalSinceNow(3600.0)
    platform.BackgroundTasks.BGTaskScheduler.sharedScheduler.submitTaskRequest(request, null)
}
