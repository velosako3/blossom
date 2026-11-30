// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.feature.sync.lan

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import platform.Foundation.NSData
import platform.Foundation.NSNetService
import platform.Foundation.NSNetServiceBrowser
import platform.Foundation.NSNetServiceBrowserDelegateProtocol
import platform.Foundation.NSNetServiceDelegateProtocol
import platform.Foundation.NSString
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.create
import platform.Foundation.dataUsingEncoding
import platform.darwin.NSObject
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue
import platform.posix.memcpy

/** iOS mDNS through Bonjour (NSNetService); runs on the main run loop. Needs NSBonjourServices in Info.plist. */
class BonjourDiscovery : PeerDiscovery {
    private var advertised: NSNetService? = null

    @Suppress("CAST_NEVER_SUCCEEDS")
    override fun advertise(deviceId: String, port: Int) = dispatch_async(dispatch_get_main_queue()) {
        advertised?.stop()
        advertised = NSNetService(domain = "local.", type = "${PeerDiscovery.SERVICE_TYPE}.", name = "blossom-$deviceId", port = port).apply {
            setTXTRecordData(NSNetService.dataFromTXTRecordDictionary(mapOf<Any?, Any?>("d" to (deviceId as NSString).dataUsingEncoding(NSUTF8StringEncoding))))
            publish()
        }
    }

    override fun found(): Flow<FoundPeer> = callbackFlow {
        val resolving = mutableSetOf<NSNetService>() // strong references until each resolves
        val resolver = object : NSObject(), NSNetServiceDelegateProtocol {
            override fun netServiceDidResolveAddress(sender: NSNetService) {
                resolving -= sender
                val txt = sender.TXTRecordData()?.let { NSNetService.dictionaryFromTXTRecordData(it) }
                val id = (txt?.get("d") as? NSData)?.bytesOrNull()?.decodeToString() ?: return
                val host = sender.addresses?.filterIsInstance<NSData>()?.firstNotNullOfOrNull { ipv4(it) } ?: return
                trySend(FoundPeer(id, host, sender.port.toInt()))
            }
        }
        val browserDelegate = object : NSObject(), NSNetServiceBrowserDelegateProtocol {
            override fun netServiceBrowser(browser: NSNetServiceBrowser, didFindService: NSNetService, moreComing: Boolean) {
                resolving += didFindService
                didFindService.delegate = resolver
                didFindService.resolveWithTimeout(5.0)
            }
        }
        val browser = NSNetServiceBrowser()
        dispatch_async(dispatch_get_main_queue()) {
            browser.delegate = browserDelegate
            browser.searchForServicesOfType("${PeerDiscovery.SERVICE_TYPE}.", inDomain = "local.")
        }
        awaitClose { dispatch_async(dispatch_get_main_queue()) { browser.stop(); resolving.forEach { it.stop() }; resolving.clear() } }
    }

    override fun close() = dispatch_async(dispatch_get_main_queue()) { advertised?.stop(); advertised = null }
}

private fun NSData.bytesOrNull(): ByteArray? {
    val n = length.toInt()
    if (n == 0) return ByteArray(0)
    val src = bytes ?: return null
    return ByteArray(n).also { out -> out.usePinned { memcpy(it.addressOf(0), src, length) } }
}

/** A sockaddr as dotted IPv4; null for IPv6 or anything else. */
private fun ipv4(data: NSData): String? {
    val b = data.bytesOrNull() ?: return null
    if (b.size < 8 || b[1].toInt() != 2 /* AF_INET */) return null
    return (4 until 8).joinToString(".") { (b[it].toInt() and 0xff).toString() }
}
