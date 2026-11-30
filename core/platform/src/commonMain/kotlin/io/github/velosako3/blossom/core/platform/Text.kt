// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.platform

/** [s] in Unicode normalization form C (composed accents), so the same words compare equal. */
expect fun nfc(s: String): String

/** SHA-1 of [bytes] as lowercase hex. */
expect fun sha1Hex(bytes: ByteArray): String

/** [s] in Unicode normalization form D (accents split off as combining marks). */
expect fun nfd(s: String): String

/** HMAC-SHA256 of [data] with [key]. */
expect fun hmacSha256(key: ByteArray, data: ByteArray): ByteArray

/** HMAC-SHA1 of [data] with [key] (TOTP codes). */
expect fun hmacSha1(key: ByteArray, data: ByteArray): ByteArray

/** MD5 of [bytes] as lowercase hex (Last.fm request signatures). */
expect fun md5Hex(bytes: ByteArray): String
