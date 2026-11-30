// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.UByteVar
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.allocArray
import kotlinx.cinterop.get
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.usePinned
import platform.CoreCrypto.CC_SHA1
import platform.CoreCrypto.CC_MD5
import platform.CoreCrypto.CC_MD5_DIGEST_LENGTH
import platform.CoreCrypto.CC_SHA1_DIGEST_LENGTH
import platform.Foundation.NSString
import platform.Foundation.precomposedStringWithCanonicalMapping
import platform.Foundation.decomposedStringWithCanonicalMapping
import platform.CoreCrypto.CCHmac
import platform.CoreCrypto.kCCHmacAlgSHA256
import platform.CoreCrypto.kCCHmacAlgSHA1
import platform.CoreCrypto.CC_SHA256_DIGEST_LENGTH

@Suppress("CAST_NEVER_SUCCEEDS")
actual fun nfc(s: String): String = (s as NSString).precomposedStringWithCanonicalMapping

@OptIn(ExperimentalForeignApi::class)
actual fun sha1Hex(bytes: ByteArray): String = memScoped {
    val out = allocArray<UByteVar>(CC_SHA1_DIGEST_LENGTH)
    bytes.usePinned { CC_SHA1(if (bytes.isEmpty()) null else it.addressOf(0), bytes.size.toUInt(), out) }
    (0 until CC_SHA1_DIGEST_LENGTH).joinToString("") { out[it].toString(16).padStart(2, '0') }
}

@Suppress("CAST_NEVER_SUCCEEDS")
actual fun nfd(s: String): String = (s as NSString).decomposedStringWithCanonicalMapping

actual fun hmacSha256(key: ByteArray, data: ByteArray): ByteArray = hmac(kCCHmacAlgSHA256, CC_SHA256_DIGEST_LENGTH, key, data)

actual fun hmacSha1(key: ByteArray, data: ByteArray): ByteArray = hmac(kCCHmacAlgSHA1, CC_SHA1_DIGEST_LENGTH, key, data)

@OptIn(ExperimentalForeignApi::class)
private fun hmac(algorithm: UInt, length: Int, key: ByteArray, data: ByteArray): ByteArray {
    val out = ByteArray(length)
    val k = if (key.isEmpty()) ByteArray(1) else key
    val d = if (data.isEmpty()) ByteArray(1) else data
    k.usePinned { kp -> d.usePinned { dp -> out.usePinned { op ->
        CCHmac(algorithm, kp.addressOf(0), key.size.toULong(), dp.addressOf(0), data.size.toULong(), op.addressOf(0))
    } } }
    return out
}

@Suppress("DEPRECATION") // CC_MD5: Last.fm's protocol asks for MD5; nothing secret depends on it.
@OptIn(ExperimentalForeignApi::class)
actual fun md5Hex(bytes: ByteArray): String = memScoped {
    val out = allocArray<UByteVar>(CC_MD5_DIGEST_LENGTH)
    bytes.usePinned { CC_MD5(if (bytes.isEmpty()) null else it.addressOf(0), bytes.size.toUInt(), out) }
    (0 until CC_MD5_DIGEST_LENGTH).joinToString("") { out[it].toString(16).padStart(2, '0') }
}
