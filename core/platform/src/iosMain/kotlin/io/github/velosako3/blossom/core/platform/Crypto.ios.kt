// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

import dev.whyoleg.cryptography.CryptographyProvider
import dev.whyoleg.cryptography.DelicateCryptographyApi
import dev.whyoleg.cryptography.algorithms.AES
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.UByteVar
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.allocArray
import kotlinx.cinterop.get
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.usePinned
import platform.CoreCrypto.CC_SHA256
import platform.CoreCrypto.CC_SHA256_DIGEST_LENGTH
import platform.Security.SecRandomCopyBytes
import platform.Security.kSecRandomDefault

/** AES-GCM through Apple's CryptoKit (cryptography-kotlin's provider): CommonCrypto has no public GCM. */
private val aesGcm by lazy { CryptographyProvider.Default.get(AES.GCM) }

@OptIn(ExperimentalForeignApi::class)
actual fun secureRandomBytes(n: Int): ByteArray = ByteArray(n).also { out ->
    if (n > 0) out.usePinned { check(SecRandomCopyBytes(kSecRandomDefault, n.toULong(), it.addressOf(0)) == 0) { "no secure random bytes" } }
}

@OptIn(ExperimentalForeignApi::class)
actual fun sha256Hex(bytes: ByteArray): String = memScoped {
    val out = allocArray<UByteVar>(CC_SHA256_DIGEST_LENGTH)
    bytes.usePinned { CC_SHA256(if (bytes.isEmpty()) null else it.addressOf(0), bytes.size.toUInt(), out) }
    (0 until CC_SHA256_DIGEST_LENGTH).joinToString("") { out[it].toString(16).padStart(2, '0') }
}

@OptIn(DelicateCryptographyApi::class)
actual fun aesGcmSeal(key: ByteArray, nonce: ByteArray, aad: ByteArray, data: ByteArray, offset: Int, length: Int): ByteArray =
    aesGcm.keyDecoder().decodeFromByteArrayBlocking(AES.Key.Format.RAW, key).cipher()
        .encryptWithIvBlocking(nonce, data.copyOfRange(offset, offset + length), aad)

@OptIn(DelicateCryptographyApi::class)
actual fun aesGcmOpen(key: ByteArray, nonce: ByteArray, aad: ByteArray, sealed: ByteArray, offset: Int, length: Int): ByteArray =
    aesGcm.keyDecoder().decodeFromByteArrayBlocking(AES.Key.Format.RAW, key).cipher()
        .decryptWithIvBlocking(nonce, sealed.copyOfRange(offset, offset + length), aad)

@OptIn(ExperimentalForeignApi::class)
actual fun sha256(bytes: ByteArray): ByteArray = memScoped {
    val out = allocArray<UByteVar>(CC_SHA256_DIGEST_LENGTH)
    bytes.usePinned { CC_SHA256(if (bytes.isEmpty()) null else it.addressOf(0), bytes.size.toUInt(), out) }
    ByteArray(CC_SHA256_DIGEST_LENGTH) { out[it].toByte() }
}

private val ecdh by lazy { CryptographyProvider.Default.get(dev.whyoleg.cryptography.algorithms.ECDH) }

actual class EcdhKeyPair actual constructor() {
    private val pair = ecdh.keyPairGenerator(dev.whyoleg.cryptography.algorithms.EC.Curve.P256).generateKeyBlocking()
    actual val publicKey: ByteArray get() = pair.publicKey.encodeToByteArrayBlocking(dev.whyoleg.cryptography.algorithms.EC.PublicKey.Format.DER)

    actual fun agree(theirPublicKey: ByteArray): ByteArray {
        val theirs = ecdh.publicKeyDecoder(dev.whyoleg.cryptography.algorithms.EC.Curve.P256)
            .decodeFromByteArrayBlocking(dev.whyoleg.cryptography.algorithms.EC.PublicKey.Format.DER, theirPublicKey)
        return pair.privateKey.sharedSecretGenerator().generateSharedSecretToByteArrayBlocking(theirs)
    }
}
