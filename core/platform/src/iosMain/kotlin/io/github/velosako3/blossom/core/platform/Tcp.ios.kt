// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.core.platform

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.allocArray
import kotlinx.cinterop.convert
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.reinterpret
import kotlinx.cinterop.sizeOf
import kotlinx.cinterop.toKString
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import kotlinx.io.IOException
import platform.posix.AF_INET
import platform.posix.AF_INET6
import platform.posix.EINPROGRESS
import platform.posix.F_GETFL
import platform.posix.F_SETFL
import platform.posix.INADDR_ANY
import platform.posix.INADDR_LOOPBACK
import platform.posix.IPPROTO_TCP
import platform.posix.O_NONBLOCK
import platform.posix.POLLOUT
import platform.posix.SOCK_STREAM
import platform.posix.SOL_SOCKET
import platform.posix.SO_ERROR
import platform.posix.SO_NOSIGPIPE
import platform.posix.SO_RCVTIMEO
import platform.posix.SO_REUSEADDR
import platform.posix.accept
import platform.posix.addrinfo
import platform.posix.bind
import platform.posix.close
import platform.posix.connect
import platform.posix.errno
import platform.posix.fcntl
import platform.posix.freeaddrinfo
import platform.posix.getaddrinfo
import platform.posix.getpeername
import platform.posix.getsockname
import platform.posix.getsockopt
import platform.darwin.inet_ntop
import platform.posix.listen
import platform.posix.poll
import platform.posix.pollfd
import platform.posix.recv
import platform.posix.send
import platform.posix.setsockopt
import platform.posix.sockaddr
import platform.posix.sockaddr_in
import platform.posix.sockaddr_in6
import platform.posix.sockaddr_storage
import platform.posix.socket
import platform.posix.socklen_tVar
import platform.posix.timeval
import kotlinx.cinterop.IntVar
import platform.darwin.freeifaddrs
import platform.darwin.getifaddrs
import platform.darwin.ifaddrs
import platform.posix.IFF_LOOPBACK
import platform.posix.IFF_UP
import kotlinx.cinterop.CPointerVar

private fun htons(v: Int): UShort = (((v and 0xff) shl 8) or ((v shr 8) and 0xff)).toUShort()
private fun ntohs(v: UShort): Int = ((v.toInt() and 0xff) shl 8) or ((v.toInt() shr 8) and 0xff)

private fun fail(what: String): Nothing = throw IOException("$what failed (errno $errno)")

private fun noSigPipe(fd: Int) = memScoped {
    val one = alloc<IntVar>().apply { value = 1 }
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, one.ptr, sizeOf<IntVar>().convert())
}

/** "1.2.3.4" or "fe80::1" from a socket address. */
private fun hostOf(addr: kotlinx.cinterop.CPointer<sockaddr>): String = memScoped {
    val buf = allocArray<kotlinx.cinterop.ByteVar>(64)
    when (addr.pointed.sa_family.toInt()) {
        AF_INET -> inet_ntop(AF_INET, addr.reinterpret<sockaddr_in>().pointed.sin_addr.ptr, buf, 64u)
        AF_INET6 -> inet_ntop(AF_INET6, addr.reinterpret<sockaddr_in6>().pointed.sin6_addr.ptr, buf, 64u)
        else -> return ""
    }
    buf.toKString().substringBefore('%')
}

actual class TcpSocket internal constructor(private val fd: Int) {
    @kotlin.concurrent.Volatile private var closed = false

    actual val remoteHost: String
        get() = memScoped {
            val addr = alloc<sockaddr_storage>()
            val len = alloc<socklen_tVar>().apply { value = sizeOf<sockaddr_storage>().convert() }
            if (getpeername(fd, addr.ptr.reinterpret(), len.ptr) != 0) "" else hostOf(addr.ptr.reinterpret())
        }

    actual var readTimeoutMs: Int = 0
        set(value) {
            field = value
            memScoped {
                val tv = alloc<timeval>().apply { tv_sec = (value / 1000).convert(); tv_usec = ((value % 1000) * 1000).convert() }
                setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, tv.ptr, sizeOf<timeval>().convert())
            }
        }

    actual fun readFully(dest: ByteArray) {
        var done = 0
        dest.usePinned { pinned ->
            while (done < dest.size) {
                val n = recv(fd, pinned.addressOf(done), (dest.size - done).convert(), 0).toInt()
                if (n == 0) throw IOException("connection closed")
                if (n < 0) fail("read")
                done += n
            }
        }
    }

    actual fun write(bytes: ByteArray) {
        var done = 0
        if (bytes.isEmpty()) return
        bytes.usePinned { pinned ->
            while (done < bytes.size) {
                val n = send(fd, pinned.addressOf(done), (bytes.size - done).convert(), 0).toInt()
                if (n <= 0) fail("write")
                done += n
            }
        }
    }

    actual fun close() {
        if (closed) return
        closed = true
        platform.posix.shutdown(fd, platform.posix.SHUT_RDWR)
        close(fd)
    }
}

actual class TcpServer actual constructor(port: Int, loopbackOnly: Boolean) {
    private val fd: Int = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP).also { if (it < 0) fail("socket") }
    @kotlin.concurrent.Volatile private var closed = false
    actual val port: Int
    actual val isClosed: Boolean get() = closed

    init {
        memScoped {
            val one = alloc<IntVar>().apply { value = 1 }
            setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, one.ptr, sizeOf<IntVar>().convert())
            val addr = alloc<sockaddr_in>().apply {
                sin_len = sizeOf<sockaddr_in>().convert()
                sin_family = AF_INET.convert()
                sin_port = htons(port)
                // INADDR_LOOPBACK in network byte order
                sin_addr.s_addr = if (loopbackOnly) (((INADDR_LOOPBACK.toUInt() and 0xffu) shl 24) or ((INADDR_LOOPBACK.toUInt() shr 24) and 0xffu) or ((INADDR_LOOPBACK.toUInt() and 0xff00u) shl 8) or ((INADDR_LOOPBACK.toUInt() shr 8) and 0xff00u)) else INADDR_ANY
            }
            if (bind(fd, addr.ptr.reinterpret(), sizeOf<sockaddr_in>().convert()) != 0) { close(fd); fail("bind") }
            if (listen(fd, 16) != 0) { close(fd); fail("listen") }
            val bound = alloc<sockaddr_in>()
            val len = alloc<socklen_tVar>().apply { value = sizeOf<sockaddr_in>().convert() }
            getsockname(fd, bound.ptr.reinterpret(), len.ptr)
            this@TcpServer.port = ntohs(bound.sin_port)
        }
    }

    actual fun accept(): TcpSocket {
        val client = accept(fd, null, null)
        if (client < 0) { if (closed) throw IOException("server closed"); fail("accept") }
        noSigPipe(client)
        return TcpSocket(client)
    }

    actual fun close() {
        if (closed) return
        closed = true
        platform.posix.shutdown(fd, platform.posix.SHUT_RDWR)
        close(fd)
    }
}

actual fun tcpConnect(host: String, port: Int, timeoutMs: Int): TcpSocket = memScoped {
    val hints = alloc<addrinfo>().apply { ai_socktype = SOCK_STREAM; ai_protocol = IPPROTO_TCP }
    val result = alloc<CPointerVar<addrinfo>>()
    if (getaddrinfo(host, port.toString(), hints.ptr, result.ptr) != 0) throw IOException("can't resolve $host")
    try {
        var ai = result.value
        var last: IOException? = null
        while (ai != null) {
            val info = ai.pointed
            val fd = socket(info.ai_family, info.ai_socktype, info.ai_protocol)
            if (fd >= 0) {
                noSigPipe(fd)
                // Non-blocking connect, so an unreachable address gives up after timeoutMs.
                val flags = fcntl(fd, F_GETFL, 0)
                fcntl(fd, F_SETFL, flags or O_NONBLOCK)
                val rc = connect(fd, info.ai_addr, info.ai_addrlen)
                val ok = if (rc == 0) true else if (errno != EINPROGRESS) false else {
                    val p = alloc<pollfd>().apply { this.fd = fd; events = POLLOUT.convert() }
                    if (poll(p.ptr, 1u, timeoutMs) == 1) {
                        val err = alloc<IntVar>()
                        val len = alloc<socklen_tVar>().apply { value = sizeOf<IntVar>().convert() }
                        getsockopt(fd, SOL_SOCKET, SO_ERROR, err.ptr, len.ptr)
                        err.value == 0
                    } else false
                }
                if (ok) {
                    fcntl(fd, F_SETFL, flags)
                    return@memScoped TcpSocket(fd)
                }
                close(fd)
                last = IOException("can't connect to $host:$port")
            }
            ai = info.ai_next
        }
        throw last ?: IOException("can't connect to $host:$port")
    } finally {
        freeaddrinfo(result.value)
    }
}

actual fun localAddresses(): List<String> = memScoped {
    val list = alloc<CPointerVar<ifaddrs>>()
    if (getifaddrs(list.ptr) != 0) return@memScoped emptyList()
    val v4 = mutableListOf<String>()
    val v6 = mutableListOf<String>()
    try {
        var p = list.value
        while (p != null) {
            val ifa = p.pointed
            val addr = ifa.ifa_addr
            val up = (ifa.ifa_flags.toInt() and IFF_UP) != 0 && (ifa.ifa_flags.toInt() and IFF_LOOPBACK) == 0
            if (addr != null && up) {
                val host = hostOf(addr)
                when (addr.pointed.sa_family.toInt()) {
                    AF_INET -> if (host.isNotEmpty()) v4 += host
                    AF_INET6 -> if (host.isNotEmpty() && !host.startsWith("fe80", ignoreCase = true)) v6 += host
                }
            }
            p = ifa.ifa_next
        }
    } finally {
        freeifaddrs(list.value)
    }
    (v4 + v6).filterNot { it.startsWith("169.254.") }.distinct()
}
