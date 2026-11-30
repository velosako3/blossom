// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

/** [n] bytes from the platform's secure random source. */
expect fun secureRandomBytes(n: Int): ByteArray

/** SHA-256 of [bytes] as lowercase hex. */
expect fun sha256Hex(bytes: ByteArray): String

/** AES-GCM (128-bit tag) encryption of [length] bytes of [data] from [offset]: ciphertext followed by the tag. */
expect fun aesGcmSeal(key: ByteArray, nonce: ByteArray, aad: ByteArray, data: ByteArray, offset: Int = 0, length: Int = data.size): ByteArray

/** Opens what [aesGcmSeal] made ([length] bytes of [sealed] from [offset]); throws when it doesn't authenticate. */
expect fun aesGcmOpen(key: ByteArray, nonce: ByteArray, aad: ByteArray, sealed: ByteArray, offset: Int = 0, length: Int = sealed.size): ByteArray
