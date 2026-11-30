// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.lan

import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals

/** Pairing words from the shared code are the words the BigInteger version (0.1.x) made, so old and new pair. */
class PairCodeCompatTest {
    private fun oldEncode(ipv4: String, secret: ByteArray): List<String> {
        val ip = ipv4.split('.').map { it.toInt() }
        var bits = java.math.BigInteger.ZERO
        (ip + secret.map { it.toInt() and 0xff }).forEach { bits = bits.shiftLeft(8).or(java.math.BigInteger.valueOf(it.toLong())) }
        return (PairCode.WORDS - 1 downTo 0).map { i -> PairCode.words[bits.shiftRight(i * 12).toInt() and 0xfff] }
    }

    @Test fun sameWordsBothWays() {
        val r = Random(42)
        repeat(500) {
            val ip = List(4) { r.nextInt(256) }.joinToString(".")
            val secret = r.nextBytes(8)
            val words = PairCode.encode(ip, secret)
            assertEquals(oldEncode(ip, secret), words)
            val back = PairCode.decode(words.joinToString(" "))!!
            assertEquals(ip, back.host)
            assertContentEquals(secret, back.secret)
        }
    }
}
