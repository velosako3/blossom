// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

/**
 * Plain blocking TCP for LAN sync (java.net on Android/desktop, POSIX sockets on iOS). Call from background threads;
 * [close] from another thread ends a blocked read or accept. Errors are [kotlinx.io.IOException]s.
 */
expect class TcpSocket {
    /** The peer's address ("192.168.1.20"). */
    val remoteHost: String
    /** A read that waits longer fails (0: no limit). */
    var readTimeoutMs: Int
    /** Fills [dest] completely or throws (the peer closed or timed out). */
    fun readFully(dest: ByteArray)
    fun write(bytes: ByteArray)
    fun close()
}

/** Listens on [port] (0: any free one), on every interface or only on loopback. */
expect class TcpServer(port: Int, loopbackOnly: Boolean = false) {
    val port: Int
    val isClosed: Boolean
    fun accept(): TcpSocket
    fun close()
}

/** Connects within [timeoutMs]. */
expect fun tcpConnect(host: String, port: Int, timeoutMs: Int): TcpSocket

/** This device's LAN addresses, IPv4 first ("192.168.1.20"), for other devices to reach it. */
expect fun localAddresses(): List<String>
