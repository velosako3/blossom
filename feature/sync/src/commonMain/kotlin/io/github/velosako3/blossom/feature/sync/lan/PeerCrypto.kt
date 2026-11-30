// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.lan

import io.github.velosako3.blossom.core.platform.EcdhKeyPair
import io.github.velosako3.blossom.core.platform.TcpSocket
import io.github.velosako3.blossom.core.platform.aesGcmOpen
import io.github.velosako3.blossom.core.platform.aesGcmSeal
import io.github.velosako3.blossom.core.platform.constantTimeEquals
import io.github.velosako3.blossom.core.platform.hmacSha256
import io.github.velosako3.blossom.core.platform.secureRandomBytes
import kotlinx.io.IOException


/** The pairing or session was refused: wrong secret, unknown device, or someone else answering at that address. */
class PairingRejected(message: String) : IOException(message)

/** Primitives on every platform (core:platform): ECDH on P-256, HMAC-SHA256, HKDF, AES-256-GCM. Same bytes as before. */
internal object PeerCrypto {
    fun randomBytes(n: Int) = secureRandomBytes(n)
    fun ephemeral(): EcdhKeyPair = EcdhKeyPair()
    fun agree(mine: EcdhKeyPair, theirEncoded: ByteArray): ByteArray = mine.agree(theirEncoded)

    fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray = hmacSha256(key, lengthPrefixed(parts)) // length-prefixed: no ambiguity

    /** HKDF-SHA256 (extract and one expand block): 32 bytes. */
    fun hkdf(secret: ByteArray, salt: ByteArray, info: String): ByteArray {
        val prk = hmacSha256(if (salt.isEmpty()) ByteArray(32) else salt, secret)
        return hmacSha256(prk, info.encodeToByteArray() + byteArrayOf(1))
    }

    fun sha256(vararg parts: ByteArray): ByteArray = io.github.velosako3.blossom.core.platform.sha256(lengthPrefixed(parts))
    fun equal(a: ByteArray, b: ByteArray) = constantTimeEquals(a, b)

    private fun lengthPrefixed(parts: Array<out ByteArray>): ByteArray {
        val out = ArrayList<Byte>(parts.sumOf { it.size + 4 })
        for (p in parts) { out += int(p.size).asList(); out += p.asList() }
        return out.toByteArray()
    }

    fun int(v: Int) = ByteArray(4) { i -> (v shr (24 - 8 * i)).toByte() }
    fun long(v: Long) = ByteArray(8) { i -> (v shr (56 - 8 * i)).toByte() }
}

/**
 * Length-prefixed frames over a socket. After [encrypt], every frame is AES-GCM with a per-direction counter nonce,
 * so frames can't be read, changed, reordered or replayed.
 */
internal class FrameChannel(private val socket: TcpSocket) : AutoCloseable {
    private var key: ByteArray? = null
    /** Before authentication only small frames are read, so a stranger can't make this side allocate much. */
    private var maxFrame = PRE_AUTH_FRAME
    private var sendDir: Byte = 0
    private var sent = 0L
    private var received = 0L

    fun encrypt(sessionKey: ByteArray, isClient: Boolean) {
        key = sessionKey; sendDir = if (isClient) 1 else 2
        maxFrame = MAX_FRAME
    }

    private fun nonce(dir: Byte, counter: Long) = byteArrayOf(dir, 0, 0, 0) + PeerCrypto.long(counter)

    fun send(bytes: ByteArray) {
        val payload = key?.let { k -> aesGcmSeal(k, nonce(sendDir, sent++), ByteArray(0), bytes) } ?: bytes
        socket.write(PeerCrypto.int(payload.size) + payload)
    }

    fun receive(): ByteArray {
        val header = ByteArray(4).also(socket::readFully)
        val size = (0 until 4).fold(0) { acc, i -> (acc shl 8) or (header[i].toInt() and 0xff) }
        if (size < 0 || size > maxFrame) throw IOException("frame too large")
        val payload = ByteArray(size).also(socket::readFully)
        val k = key ?: return payload
        val recvDir: Byte = if (sendDir == 1.toByte()) 2 else 1
        return try {
            aesGcmOpen(k, nonce(recvDir, received++), ByteArray(0), payload)
        } catch (e: Exception) {
            throw PairingRejected("a frame failed authentication")
        }
    }

    override fun close() = socket.close()

    private companion object {
        const val PRE_AUTH_FRAME = 16 * 1024
        const val MAX_FRAME = 64 * 1024 * 1024
    }
}

/** A tiny lock for the few non-suspending critical sections (pairing windows): every platform, no JVM monitor. */
internal class SpinLock {
    private val held = kotlin.concurrent.atomics.AtomicBoolean(false)
    fun <T> withLock(block: () -> T): T {
        while (!held.compareAndSet(false, true)) { /* the sections are a few field writes */ }
        try { return block() } finally { held.store(false) }
    }
}

/** A map safe to share between coroutines (an immutable map swapped by compare-and-set). */
class SharedMap<K, V> {
    private val ref = kotlin.concurrent.atomics.AtomicReference(emptyMap<K, V>())
    operator fun get(key: K): V? = ref.load()[key]
    operator fun set(key: K, value: V) = update { it + (key to value) }
    fun remove(key: K) = update { it - key }
    fun toMap(): Map<K, V> = ref.load()
    private inline fun update(f: (Map<K, V>) -> Map<K, V>) { while (true) { val old = ref.load(); if (ref.compareAndSet(old, f(old))) return } }
}
