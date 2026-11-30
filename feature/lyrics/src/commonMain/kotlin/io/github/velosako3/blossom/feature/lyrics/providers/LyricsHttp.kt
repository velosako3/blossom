// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/LyricsHttp.kt (GPL-3.0).
// Modified for blossom, 2026: package and HTTP client wiring (Ktor, so it runs on iOS too).
package io.github.velosako3.blossom.feature.lyrics.providers

import io.github.velosako3.blossom.feature.lyrics.providers.Http
import kotlinx.serialization.json.Json

/**
 * Shared plumbing for the lyric providers.
 *
 * They are all raced against each other by [LyricsRepository], so a provider
 * that hangs holds up the whole lookup. [LYRICS_TIMEOUT_SECONDS] is deliberately
 * far shorter than [Http]'s stream-oriented timeouts: a lyric that arrives
 * after the second chorus is of no use to anyone, and the fallbacks behind it
 * are the better answer.
 */
private const val LYRICS_TIMEOUT_SECONDS = 6L

internal const val LYRICS_AGENT = "blossom (https://github.com/velosako3/blossom)"

val lyricsJson = Json { ignoreUnknownKeys = true; isLenient = true }

/** Body of a successful GET, or null for any failure at all. */
internal fun lyricsGet(url: String): String? =
    Http.call(url, mapOf("User-Agent" to LYRICS_AGENT, "Accept" to "application/json"), timeoutMs = LYRICS_TIMEOUT_SECONDS * 1000, connectTimeoutMs = 3_000)
        ?.takeIf { it.isSuccessful }?.body

// PaxSenix's authenticated routes often have to query an upstream catalogue
// before answering. Keep the fast deadline for the ordinary providers, but
// match PaxSenix's own client timeout here so valid requests are not discarded
// while its backend is still resolving a track.
/** Body of an authenticated provider GET without service-specific browser headers. */
internal fun lyricsGetBearer(url: String, bearer: String): String? {
    if (bearer.isBlank()) return null
    return Http.call(
        url,
        mapOf("User-Agent" to LYRICS_AGENT, "Accept" to "application/json, text/plain, */*", "Authorization" to "Bearer $bearer"),
        timeoutMs = 15_000, connectTimeoutMs = 10_000,
    )?.takeIf { it.isSuccessful }?.body
}

/**
 * [lyricsGet], with a bearer token and the headers Apple's own web player
 * sends alongside one — `amp-api.music.apple.com` answers a token with no
 * `Origin` at all the same way it answers a wrong one, with a 403.
 */
internal fun lyricsGetAuthorized(url: String, bearer: String): String? = Http.call(
    url,
    mapOf(
        "User-Agent" to LYRICS_AGENT, "Accept" to "application/json", "Authorization" to "Bearer $bearer",
        "Origin" to "https://music.apple.com", "Referer" to "https://music.apple.com/",
    ),
    timeoutMs = LYRICS_TIMEOUT_SECONDS * 1000, connectTimeoutMs = 3_000,
)?.takeIf { it.isSuccessful }?.body
