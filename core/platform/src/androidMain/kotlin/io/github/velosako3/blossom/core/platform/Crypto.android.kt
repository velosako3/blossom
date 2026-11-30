// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

private val random = SecureRandom()
private val ciphers = ThreadLocal.withInitial { Cipher.getInstance("AES/GCM/NoPadding") }

actual fun secureRandomBytes(n: Int): ByteArray = ByteArray(n).also(random::nextBytes)

actual fun sha256Hex(bytes: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

// A fresh Cipher per seal: javax refuses (rightly) to encrypt twice with one key and nonce on a reused instance.
actual fun aesGcmSeal(key: ByteArray, nonce: ByteArray, aad: ByteArray, data: ByteArray, offset: Int, length: Int): ByteArray =
    Cipher.getInstance("AES/GCM/NoPadding").run {
        init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
        updateAAD(aad)
        doFinal(data, offset, length)
    }

actual fun aesGcmOpen(key: ByteArray, nonce: ByteArray, aad: ByteArray, sealed: ByteArray, offset: Int, length: Int): ByteArray =
    ciphers.get().run {
        init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
        updateAAD(aad)
        doFinal(sealed, offset, length)
    }

actual fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

actual class EcdhKeyPair actual constructor() {
    private val pair = java.security.KeyPairGenerator.getInstance("EC").apply { initialize(java.security.spec.ECGenParameterSpec("secp256r1"), random) }.generateKeyPair()
    actual val publicKey: ByteArray get() = pair.public.encoded

    actual fun agree(theirPublicKey: ByteArray): ByteArray {
        val theirs = java.security.KeyFactory.getInstance("EC").generatePublic(java.security.spec.X509EncodedKeySpec(theirPublicKey))
        return javax.crypto.KeyAgreement.getInstance("ECDH").apply { init(pair.private); doPhase(theirs, true) }.generateSecret()
    }
}
