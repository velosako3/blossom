// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

import dev.whyoleg.cryptography.CryptographyProvider
import dev.whyoleg.cryptography.DelicateCryptographyApi
import dev.whyoleg.cryptography.algorithms.AES
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFails

class CryptoTest {
    private val key = Random(1).nextBytes(32)
    private val nonce = Random(2).nextBytes(12)
    private val aad = byteArrayOf(0, 0, 0, 0, 0, 0, 0, 7, 1)
    private val data = Random(3).nextBytes(70_000)

    @Test fun sealOpenRoundTripAndTamperFails() {
        val sealed = aesGcmSeal(key, nonce, aad, data, 5, 65_536)
        assertEquals(65_536 + 16, sealed.size)
        assertContentEquals(data.copyOfRange(5, 65_541), aesGcmOpen(key, nonce, aad, sealed))
        sealed[100] = (sealed[100] + 1).toByte()
        assertFails { aesGcmOpen(key, nonce, aad, sealed) }
    }

    /** iOS seals through cryptography-kotlin with these exact calls; its output must equal javax.crypto's. */
    @OptIn(DelicateCryptographyApi::class)
    @Test fun theLibraryIosUsesMatchesJavax() {
        val k = CryptographyProvider.Default.get(AES.GCM).keyDecoder().decodeFromByteArrayBlocking(AES.Key.Format.RAW, key)
        val theirs = k.cipher().encryptWithIvBlocking(nonce, data, aad)
        assertContentEquals(aesGcmSeal(key, nonce, aad, data), theirs)
        assertContentEquals(data, k.cipher().decryptWithIvBlocking(nonce, aesGcmSeal(key, nonce, aad, data), aad))
    }

    @Test fun digests() {
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", sha256Hex("abc".encodeToByteArray()))
        assertEquals("900150983cd24fb0d6963f7d28e17f72", md5Hex("abc".encodeToByteArray()))
        // RFC 4231 test case 2 / RFC 2202 test case 2.
        assertEquals("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843", hmacSha256("Jefe".encodeToByteArray(), "what do ya want for nothing?".encodeToByteArray()).joinToString("") { (it.toInt() and 0xff).toString(16).padStart(2, '0') })
        assertEquals("effcdf6ae5eb2fa2d27416d5f184df9c259a7c79", hmacSha1("Jefe".encodeToByteArray(), "what do ya want for nothing?".encodeToByteArray()).joinToString("") { (it.toInt() and 0xff).toString(16).padStart(2, '0') })
        assertEquals(32, secureRandomBytes(32).size)
    }
}

/** LAN pairing: an iPhone (cryptography-kotlin) and an Android phone (javax) must agree on the same secret. */
class EcdhCompatTest {
    @Test fun javaxAndTheLibraryIosUsesAgree() {
        val provider = CryptographyProvider.Default.get(dev.whyoleg.cryptography.algorithms.ECDH)
        val theirs = provider.keyPairGenerator(dev.whyoleg.cryptography.algorithms.EC.Curve.P256).generateKeyBlocking()
        val theirDer = theirs.publicKey.encodeToByteArrayBlocking(dev.whyoleg.cryptography.algorithms.EC.PublicKey.Format.DER)
        val mine = EcdhKeyPair()
        val mineDecoded = provider.publicKeyDecoder(dev.whyoleg.cryptography.algorithms.EC.Curve.P256)
            .decodeFromByteArrayBlocking(dev.whyoleg.cryptography.algorithms.EC.PublicKey.Format.DER, mine.publicKey)
        val fromJavax = mine.agree(theirDer)
        val fromLibrary = theirs.privateKey.sharedSecretGenerator().generateSharedSecretToByteArrayBlocking(mineDecoded)
        assertEquals(32, fromJavax.size)
        assertContentEquals(fromJavax, fromLibrary)
        val a = EcdhKeyPair(); val b = EcdhKeyPair()
        assertContentEquals(a.agree(b.publicKey), b.agree(a.publicKey))
    }
}
