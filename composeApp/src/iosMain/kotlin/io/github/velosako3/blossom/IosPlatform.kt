// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.useContents
import platform.CoreGraphics.CGRectMake
import platform.Foundation.NSDocumentDirectory
import platform.Foundation.NSFileManager
import platform.Foundation.NSSearchPathForDirectoriesInDomains
import platform.Foundation.NSURL
import platform.Foundation.NSUserDomainMask
import platform.UIKit.UIActivityViewController
import platform.UIKit.popoverPresentationController
import platform.UIKit.UIApplication
import platform.UIKit.UIDocumentPickerDelegateProtocol
import platform.UIKit.UIDocumentPickerViewController
import platform.UIKit.UIViewController
import platform.UIKit.UIWindow
import platform.UIKit.UIWindowScene
import platform.UniformTypeIdentifiers.UTTypeAudio
import platform.darwin.NSObject

/** The view controller on top (a sheet, or the app itself), to present system screens from. */
internal fun topViewController(): UIViewController? {
    var vc = UIApplication.sharedApplication.connectedScenes.filterIsInstance<UIWindowScene>()
        .flatMap { it.windows.filterIsInstance<UIWindow>() }.firstOrNull { it.isKeyWindow() }?.rootViewController
    while (vc?.presentedViewController != null) vc = vc.presentedViewController
    return vc
}

/** The share sheet for [text]; anchored mid-screen on iPad. */
internal fun shareText(text: String) {
    val top = topViewController() ?: return
    val sheet = UIActivityViewController(activityItems = listOf(text), applicationActivities = null)
    sheet.popoverPresentationController?.let { p ->
        p.sourceView = top.view
        top.view.bounds.useContents { p.sourceRect = CGRectMake(size.width / 2, size.height / 2, 1.0, 1.0) }
    }
    top.presentViewController(sheet, animated = true, completion = null)
}

/** blossom's folder in Files ("On My iPhone › blossom"): where picked songs are copied and the library looks. */
internal val documentsDir: String = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, true).first() as String

private var pickerDelegate: NSObject? = null // UIKit holds the delegate weakly

/** The Files picker for audio; picked songs are copied into [documentsDir], then [onDone] runs. */
internal fun pickAudioFiles(onDone: () -> Unit) {
    val top = topViewController() ?: return
    val picker = UIDocumentPickerViewController(forOpeningContentTypes = listOf(UTTypeAudio), asCopy = true)
    picker.allowsMultipleSelection = true
    val delegate = object : NSObject(), UIDocumentPickerDelegateProtocol {
        override fun documentPicker(controller: UIDocumentPickerViewController, didPickDocumentsAtURLs: List<*>) {
            val fm = NSFileManager.defaultManager
            for (url in didPickDocumentsAtURLs.filterIsInstance<NSURL>()) {
                val name = url.lastPathComponent ?: continue
                val stem = name.substringBeforeLast('.')
                val ext = name.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
                var target = "$documentsDir/$name"
                var n = 2
                while (fm.fileExistsAtPath(target)) target = "$documentsDir/$stem (${n++})$ext"
                fm.moveItemAtURL(url, NSURL.fileURLWithPath(target), null)
            }
            pickerDelegate = null
            onDone()
        }

        override fun documentPickerWasCancelled(controller: UIDocumentPickerViewController) { pickerDelegate = null }
    }
    pickerDelegate = delegate
    picker.delegate = delegate
    top.presentViewController(picker, animated = true, completion = null)
}
