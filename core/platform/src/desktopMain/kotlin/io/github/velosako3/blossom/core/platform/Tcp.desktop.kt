// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

import java.io.DataInputStream
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket

actual class TcpSocket internal constructor(private val socket: Socket) {
    private val input = DataInputStream(socket.getInputStream().buffered())
    private val output = socket.getOutputStream().buffered()
    actual val remoteHost: String get() = socket.inetAddress.hostAddress.substringBefore('%')
    actual var readTimeoutMs: Int
        get() = socket.soTimeout
        set(value) { socket.soTimeout = value }
    actual fun readFully(dest: ByteArray) = input.readFully(dest)
    actual fun write(bytes: ByteArray) { output.write(bytes); output.flush() }
    actual fun close() = socket.close()
}

actual class TcpServer actual constructor(port: Int, loopbackOnly: Boolean) {
    private val socket = ServerSocket().apply {
        reuseAddress = true
        bind(InetSocketAddress(if (loopbackOnly) InetAddress.getLoopbackAddress() else null, port))
    }
    actual val port: Int get() = socket.localPort
    actual val isClosed: Boolean get() = socket.isClosed
    actual fun accept(): TcpSocket = TcpSocket(socket.accept())
    actual fun close() = socket.close()
}

actual fun tcpConnect(host: String, port: Int, timeoutMs: Int): TcpSocket =
    TcpSocket(Socket().apply { connect(InetSocketAddress(host, port), timeoutMs) })

actual fun localAddresses(): List<String> = runCatching {
    NetworkInterface.getNetworkInterfaces().toList().filter { it.isUp && !it.isLoopback && !it.isVirtual }
        .flatMap { it.inetAddresses.toList() }
        .filter { !it.isLoopbackAddress && !it.isLinkLocalAddress && !it.isMulticastAddress }
        .sortedBy { if (it is Inet4Address) 0 else 1 }
        .map { it.hostAddress.substringBefore('%') }
        .distinct()
}.getOrDefault(emptyList())
