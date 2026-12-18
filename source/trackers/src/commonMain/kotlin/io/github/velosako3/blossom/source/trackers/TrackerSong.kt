// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.core.model.AlbumRef
import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import kotlinx.serialization.Serializable

/**
 * One song on a community tracker. [title] is the name shown (version tags such as `[V2]` kept, a fan edit marked
 * `[Yedit]`); [kind] is the tracker's "Available Length" (OG File, Full, Snippet, …).
 */
@Serializable
data class TrackerSong(
    val title: String,
    val artist: String,
    val era: String,
    val eraArtworkUrl: String? = null,
    val credits: String? = null,
    val notes: String? = null,
    val durationMs: Long = 0,
    val kind: String = "",
    val quality: String? = null,
    val links: List<String> = emptyList(),
    val leakDate: String? = null,
    val edit: Boolean = false,
    /** Where the entry came from: "ArtistGrid", "yetracker.cc", "archive.org". */
    val source: String = "",
) {
    /** The whole song: an OG file, a full leak, a tagged or bounced full version. */
    val isFull: Boolean get() = isFullKind(kind)

    /** What blossom plays it through: the first link it can stream. */
    val trackId: TrackId? get() = links.firstNotNullOfOrNull(::trackIdForLink)

    fun toTrack(): Track? {
        val id = trackId ?: return null
        return Track(
            id = id,
            title = title,
            artists = listOf(ArtistRef(null, artist)),
            album = AlbumRef(null, era),
            durationMs = durationMs,
            artworkUrl = eraArtworkUrl,
        )
    }
}

@Serializable
data class TrackerEra(val name: String, val artworkUrl: String? = null, val description: String? = null, val songs: List<TrackerSong>)

/** Every unreleased song known for one artist, by era (album), merged from all trackers. */
@Serializable
data class ArtistCatalog(val artist: String, val eras: List<TrackerEra>, val fetchedAtMs: Long = 0) {
    val songs: List<TrackerSong> get() = eras.flatMap { it.songs }
}

/** "OG File", "Full", "Full HQ", "Tagged", "Stem Bounce"… — a complete song, not a snippet or a partial. */
fun isFullKind(kind: String): Boolean {
    val k = kind.trim().lowercase()
    if (k.isEmpty()) return false
    if ("snippet" in k || "partial" in k || "beat" in k || "lost" in k) return false
    return k.startsWith("og") || k.startsWith("full") || k == "tagged" || k.endsWith("bounce") || k == "complete"
}
