// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.feature.sync.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.UIKitView
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.useContents
import kotlinx.cinterop.usePinned
import platform.AVFoundation.AVCaptureConnection
import platform.AVFoundation.AVCaptureDevice
import platform.AVFoundation.AVCaptureDeviceInput
import platform.AVFoundation.AVCaptureMetadataOutput
import platform.AVFoundation.AVCaptureMetadataOutputObjectsDelegateProtocol
import platform.AVFoundation.AVCaptureOutput
import platform.AVFoundation.AVCaptureSession
import platform.AVFoundation.AVCaptureVideoPreviewLayer
import platform.AVFoundation.AVLayerVideoGravityResizeAspectFill
import platform.AVFoundation.AVMediaTypeVideo
import platform.AVFoundation.AVMetadataMachineReadableCodeObject
import platform.AVFoundation.AVMetadataObjectTypeQRCode
import platform.AVFoundation.requestAccessForMediaType
import platform.CoreGraphics.CGBitmapContextCreate
import platform.CoreGraphics.CGColorSpaceCreateDeviceGray
import platform.CoreGraphics.CGContextDrawImage
import platform.CoreGraphics.CGImageGetHeight
import platform.CoreGraphics.CGImageGetWidth
import platform.CoreGraphics.CGRectMake
import platform.CoreGraphics.CGImageAlphaInfo
import platform.CoreImage.CIContext
import platform.CoreImage.CIFilter
import platform.CoreImage.createCGImage
import platform.CoreImage.filterWithName
import platform.Foundation.NSData
import platform.Foundation.NSString
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.dataUsingEncoding
import platform.Foundation.setValue
import platform.QuartzCore.CATransaction
import platform.UIKit.UIView
import platform.darwin.NSObject
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_global_queue
import platform.darwin.dispatch_get_main_queue
import platform.darwin.DISPATCH_QUEUE_PRIORITY_DEFAULT

/** CoreImage's QR generator (one pixel per module), read back as modules. */
@Suppress("CAST_NEVER_SUCCEEDS")
actual fun qrMatrix(text: String): List<BooleanArray> {
    val filter = CIFilter.filterWithName("CIQRCodeGenerator") ?: return emptyList()
    filter.setValue((text as NSString).dataUsingEncoding(NSUTF8StringEncoding), forKey = "inputMessage")
    filter.setValue("M", forKey = "inputCorrectionLevel")
    val image = filter.outputImage ?: return emptyList()
    val cg = CIContext.contextWithOptions(null).createCGImage(image, fromRect = image.extent) ?: return emptyList()
    val w = CGImageGetWidth(cg).toInt()
    val h = CGImageGetHeight(cg).toInt()
    val pixels = ByteArray(w * h)
    pixels.usePinned { pinned ->
        val ctx = CGBitmapContextCreate(pinned.addressOf(0), w.toULong(), h.toULong(), 8u, w.toULong(), CGColorSpaceCreateDeviceGray(), CGImageAlphaInfo.kCGImageAlphaNone.value)
        CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, w.toDouble(), h.toDouble()), cg)
    }
    // CoreImage puts a one-module quiet zone around the code; the caller draws its own white margin.
    val rows = (0 until h).map { y -> BooleanArray(w) { x -> (pixels[y * w + x].toInt() and 0xff) < 128 } }
    val trim = if (rows.isNotEmpty() && rows.first().none { it } && rows.last().none { it } && rows.all { !it.first() && !it.last() }) 1 else 0
    return rows.subList(trim, rows.size - trim).map { it.copyOfRange(trim, it.size - trim) }
}

actual val hasQrScanner: Boolean = true

/** The camera with AVFoundation's QR detection; [onCode] gets each code's text (on the main thread). */
@Composable
actual fun QrScanner(onCode: (String) -> Unit, modifier: Modifier) {
    val callback = rememberUpdatedState(onCode)
    val scanner = remember { CameraScanner { callback.value(it) } }
    DisposableEffect(Unit) { onDispose { scanner.stop() } }
    UIKitView(factory = { scanner.view }, modifier = modifier, update = { scanner.layout() })
}

private class CameraScanner(private val onCode: (String) -> Unit) {
    val view = UIView()
    private val session = AVCaptureSession()
    private val preview = AVCaptureVideoPreviewLayer(session = session).apply { videoGravity = AVLayerVideoGravityResizeAspectFill }
    private val delegate = object : NSObject(), AVCaptureMetadataOutputObjectsDelegateProtocol {
        override fun captureOutput(output: AVCaptureOutput, didOutputMetadataObjects: List<*>, fromConnection: AVCaptureConnection) {
            didOutputMetadataObjects.filterIsInstance<AVMetadataMachineReadableCodeObject>().firstNotNullOfOrNull { it.stringValue }?.let(onCode)
        }
    }

    init {
        view.layer.addSublayer(preview)
        AVCaptureDevice.requestAccessForMediaType(AVMediaTypeVideo) { granted -> if (granted) start() }
    }

    private fun start() = dispatch_async(dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT.toLong(), 0u)) {
        val device = AVCaptureDevice.defaultDeviceWithMediaType(AVMediaTypeVideo) ?: return@dispatch_async
        val input = AVCaptureDeviceInput.deviceInputWithDevice(device, null) ?: return@dispatch_async
        if (session.canAddInput(input)) session.addInput(input)
        val output = AVCaptureMetadataOutput()
        if (session.canAddOutput(output)) {
            session.addOutput(output)
            output.setMetadataObjectsDelegate(delegate, dispatch_get_main_queue())
            output.metadataObjectTypes = listOf(AVMetadataObjectTypeQRCode)
        }
        session.startRunning()
    }

    fun layout() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        preview.frame = view.bounds
        CATransaction.commit()
    }

    fun stop() = dispatch_async(dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT.toLong(), 0u)) { session.stopRunning() }
}

/** iOS syncs through Dropbox or WebDAV (the owner's choice); no folder backend, so no picker. */
@Composable
actual fun rememberFolderPicker(onPicked: (String) -> Unit): (() -> Unit)? = null
