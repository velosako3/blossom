// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.youtubemusic

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.source.api.SearchFilter
import kotlin.concurrent.atomics.AtomicReference
import kotlin.math.abs

/**
 * blossom plays songs uncensored. YouTube Music often has a clean (bleeped) and an explicit upload of the same
 * song, and search, imports and radio can land on the clean one. Before a song plays or is saved, this finds its
 * explicit version (same title, same main artist, same length) and plays that instead. Answers are remembered.
 */
class ExplicitVersions(private val search: suspend (String) -> List<Track>) {
    constructor(ytm: YtmSource) : this({ q -> ytm.search(q, SearchFilter.SONGS).songs })

    private val known = AtomicReference(emptyMap<TrackId, TrackId>())

    /** The explicit version's ID, or [track]'s own when it is explicit, has none, or the lookup fails. */
    suspend fun of(track: Track): TrackId {
        if (track.id.kind != SourceKind.YOUTUBE_MUSIC || track.explicit) return track.id
        known.load()[track.id]?.let { return it }
        val found = runCatching { search((listOf(track.title) + track.artists.take(1).map { it.name }).joinToString(" ")) }
            .getOrNull() ?: return track.id // not remembered: try again next time
        val twin = found.firstOrNull { it.explicit && sameSong(it, track) }?.id ?: track.id
        while (true) { val old = known.load(); if (known.compareAndSet(old, old + (track.id to twin))) break }
        return twin
    }

    companion object {
        private fun norm(s: String) = s.lowercase()
            .replace(Regex("""[(\[][^)\]]*\b(clean|explicit|radio edit|edited)\b[^)\]]*[)\]]"""), " ")
            .replace(Regex("""[^\p{L}\p{N}]+"""), " ").trim()

        /** The same recording: title and main artist match, and the lengths are within 3 s (when both are known). */
        fun sameSong(a: Track, b: Track): Boolean =
            norm(a.title) == norm(b.title) &&
                norm(a.artists.firstOrNull()?.name.orEmpty()) == norm(b.artists.firstOrNull()?.name.orEmpty()) &&
                (a.durationMs <= 0 || b.durationMs <= 0 || abs(a.durationMs - b.durationMs) <= 3_000)
    }
}
