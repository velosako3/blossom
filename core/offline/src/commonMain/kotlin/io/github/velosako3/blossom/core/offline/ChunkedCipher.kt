// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.offline

import io.github.velosako3.blossom.core.platform.aesGcmSeal
import io.github.velosako3.blossom.core.platform.secureRandomBytes
import okio.BufferedSink
import okio.Source
import okio.buffer


class CacheCorruptedException(message: String, cause: Throwable? = null) : Exception(message, cause)

/**
 * Offline files: AES-256-GCM in independent 64 KiB chunks, so any position can be read without decrypting the rest.
 *
 * Header (17 bytes): `BLSM`, version 2, chunk size (int), a random 8-byte nonce prefix. Then each chunk's ciphertext
 * and 16-byte tag. Chunk nonce = prefix + 4-byte chunk index. (8 random bytes per file, not 4: with 4, two files
 * under the same key share a nonce with ~0.3% odds at 5,000 files, which breaks GCM.) The chunk's associated data is its index and whether it
 * is the last one, so reordering, swapping or truncating chunks fails authentication.
 */

object ChunkedCipher {
    const val CHUNK = 65536
    const val TAG = 16
    const val HEADER = 17
    private val MAGIC = "BLSM".encodeToByteArray()
    private const val VERSION: Byte = 2

    fun encrypt(input: Source, output: BufferedSink, key: ByteArray) {
        val enc = ChunkedEncryptor.create(output, key)
        val src = input.buffer()
        val buf = ByteArray(CHUNK)
        while (true) { val n = src.read(buf); if (n < 0) break; enc.write(buf, 0, n) }
        enc.finish()
    }

    internal fun header(prefix: ByteArray): ByteArray = MAGIC + byteArrayOf(VERSION) + intBytes(CHUNK) + prefix

    internal fun readHeader(bytes: ByteArray): ByteArray {
        if (bytes.size < HEADER || !bytes.copyOfRange(0, 4).contentEquals(MAGIC) || bytes[4] != VERSION ||
            readInt(bytes, 5) != CHUNK
        ) throw CacheCorruptedException("not a blossom offline file")
        return bytes.copyOfRange(9, HEADER)
    }

    internal fun nonce(prefix: ByteArray, index: Long): ByteArray {
        require(index in 0..Int.MAX_VALUE.toLong()) { "chunk index out of range" } // 2^31 × 64 KiB: far beyond any song
        return prefix + intBytes(index.toInt())
    }

    internal fun aad(index: Long, last: Boolean): ByteArray = longBytes(index) + byteArrayOf(if (last) 1 else 0)

    // Big-endian, as java.nio.ByteBuffer wrote them (the file format predates the shared code).
    private fun intBytes(v: Int) = ByteArray(4) { i -> (v shr (24 - 8 * i)).toByte() }
    private fun longBytes(v: Long) = ByteArray(8) { i -> (v shr (56 - 8 * i)).toByte() }
    private fun readInt(b: ByteArray, at: Int) = (0 until 4).fold(0) { acc, i -> (acc shl 8) or (b[at + i].toInt() and 0xff) }
}

/**
 * Encrypts a stream as it arrives. One full chunk is held back until more data shows it isn't the last, so every
 * chunk already on disk is final and a broken download can resume after [chunksWritten] chunks.
 */
class ChunkedEncryptor private constructor(
    private val out: BufferedSink,
    private val key: ByteArray,
    private val prefix: ByteArray,
    startIndex: Long,
) {
    private val pending = ByteArray(ChunkedCipher.CHUNK)
    private var filled = 0
    var chunksWritten = startIndex
        private set

    fun write(src: ByteArray, offset: Int, length: Int) {
        var off = offset
        var left = length
        while (left > 0) {
            if (filled == ChunkedCipher.CHUNK) flush(last = false)
            val n = minOf(left, ChunkedCipher.CHUNK - filled)
            src.copyInto(pending, filled, off, off + n)
            filled += n; off += n; left -= n
        }
    }

    fun finish() { flush(last = true); out.flush() }

    private fun flush(last: Boolean) {
        out.write(aesGcmSeal(key, ChunkedCipher.nonce(prefix, chunksWritten), ChunkedCipher.aad(chunksWritten, last), pending, 0, filled))
        chunksWritten++; filled = 0
    }

    companion object {
        /** A new file: writes the header first. */
        fun create(out: BufferedSink, key: ByteArray): ChunkedEncryptor {
            val prefix = secureRandomBytes(8)
            out.write(ChunkedCipher.header(prefix))
            return ChunkedEncryptor(out, key, prefix, 0)
        }

        /** Appends to a file whose header and first [chunks] chunks are already written. */
        fun resume(out: BufferedSink, key: ByteArray, prefix: ByteArray, chunks: Long) = ChunkedEncryptor(out, key, prefix, chunks)
    }
}
