// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.offline

import io.github.velosako3.blossom.core.offline.ChunkedCipher.CHUNK
import io.github.velosako3.blossom.core.offline.ChunkedCipher.HEADER
import io.github.velosako3.blossom.core.offline.ChunkedCipher.TAG
import io.github.velosako3.blossom.core.platform.aesGcmOpen
import okio.FileHandle
import okio.FileSystem
import okio.Path
import okio.SYSTEM

/** Random-access reads of a [ChunkedCipher] file. Keeps the last decrypted chunk. Not thread-safe. */
class DecryptingReader(file: Path, private val key: ByteArray, fileSystem: FileSystem = FileSystem.SYSTEM) {
    private val handle: FileHandle = fileSystem.openReadOnly(file)
    private val prefix: ByteArray
    private val chunks: Long
    private val length: Long
    val plainLength: Long
    private var cachedIndex = -1L
    private var cached = ByteArray(0)
    private val sealed = ByteArray(CHUNK + TAG)

    init {
        val header = ByteArray(HEADER)
        try {
            if (handle.read(0, header, 0, HEADER) != HEADER) throw CacheCorruptedException("unreadable header")
            prefix = ChunkedCipher.readHeader(header)
            length = handle.size()
        } catch (e: Exception) {
            handle.close()
            throw e as? CacheCorruptedException ?: CacheCorruptedException("unreadable header", e)
        }
        val body = length - HEADER
        chunks = (body + CHUNK + TAG - 1) / (CHUNK + TAG)
        plainLength = body - chunks * TAG
        if (chunks == 0L || plainLength < 0) { handle.close(); throw CacheCorruptedException("no chunks") }
    }

    /** Copies up to [length] bytes from [position]; returns the count, or -1 at the end. */
    fun read(position: Long, dest: ByteArray, offset: Int, length: Int): Int {
        if (position >= plainLength) return -1
        if (length == 0) return 0
        val index = position / CHUNK
        val chunk = chunk(index)
        val within = (position - index * CHUNK).toInt()
        val n = minOf(length, chunk.size - within)
        chunk.copyInto(dest, offset, within, within + n)
        return n
    }

    private fun chunk(index: Long): ByteArray {
        if (index == cachedIndex) return cached
        val start = HEADER + index * (CHUNK + TAG)
        val size = try {
            minOf((CHUNK + TAG).toLong(), length - start).toInt().also { n ->
                if (n < TAG) throw CacheCorruptedException("file truncated at chunk $index")
                var read = 0
                while (read < n) { val got = handle.read(start + read, sealed, read, n - read); if (got <= 0) throw CacheCorruptedException("file truncated at chunk $index"); read += got }
            }
        } catch (e: CacheCorruptedException) {
            throw e
        } catch (e: Exception) {
            throw CacheCorruptedException("unreadable chunk $index", e)
        }
        cached = try {
            aesGcmOpen(key, ChunkedCipher.nonce(prefix, index), ChunkedCipher.aad(index, index == chunks - 1), sealed, 0, size)
        } catch (e: Exception) {
            cachedIndex = -1
            throw CacheCorruptedException("chunk $index failed authentication", e)
        }
        cachedIndex = index
        return cached
    }

    fun close() = handle.close()
}
