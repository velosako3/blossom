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

/** SHA-256 of [bytes]. */
expect fun sha256(bytes: ByteArray): ByteArray

/** A fresh P-256 key pair for ECDH. [publicKey] is X.509 SubjectPublicKeyInfo (DER), as Java encodes EC keys. */
expect class EcdhKeyPair() {
    val publicKey: ByteArray
    /** The raw shared secret (the x coordinate, 32 bytes) with [theirPublicKey] (DER). */
    fun agree(theirPublicKey: ByteArray): ByteArray
}

/** Compares in time independent of where they differ. */
fun constantTimeEquals(a: ByteArray, b: ByteArray): Boolean {
    if (a.size != b.size) return false
    var diff = 0
    for (i in a.indices) diff = diff or (a[i].toInt() xor b[i].toInt())
    return diff == 0
}
