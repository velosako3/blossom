// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import kotlinx.coroutines.CancellationException
import kotlin.time.Clock
import kotlin.time.Duration.Companion.days
import kotlin.time.Instant

/** What providers are asked. [videoId] lets the YouTube sources match the exact upload. */
data class LyricsQuery(val title: String, val artists: List<String>, val album: String?, val durationMs: Long, val videoId: String? = null)

/** The online lookup. In the app it is BitChord's `LyricsRepository` (see [bitChordLyrics]). */
fun interface OnlineLyrics {
    suspend fun lyrics(q: LyricsQuery): Lyrics?
}

/** Sidecar `.lrc` files and embedded lyrics tags, for local files. */
fun interface LocalLyricsSource {
    suspend fun lyrics(track: Track): Lyrics?
}

data class CachedLyrics(val lyrics: Lyrics?, val fetchedAt: Instant)

interface LyricsCache {
    suspend fun get(id: TrackId): CachedLyrics?
    suspend fun put(id: TrackId, lyrics: Lyrics?, at: Instant)
}

/**
 * Local (sidecar, then embedded tags; local files only) → cache → [online].
 *
 * Timed lyrics are kept for good. Plain ones are retried after [PLAIN_RETRY] (a synced source may have been down or
 * slow), keeping the plain copy if the retry finds nothing better. "None found" is kept for [NEGATIVE_TTL]; a failed
 * lookup (offline, an error) is not cached at all.
 */
class LyricsResolver(
    private val online: OnlineLyrics,
    private val local: LocalLyricsSource,
    private val cache: LyricsCache,
    private val clock: Clock,
) {
    /** Lyrics as sung: masked swears are restored (see [uncensored]), cached ones included. */
    suspend fun resolve(track: Track): Lyrics? = resolveRaw(track)?.uncensored()

    private suspend fun resolveRaw(track: Track): Lyrics? {
        // Local files: sidecar/tag first, every time, so a newly added .lrc shows up at once.
        if (track.id.kind == SourceKind.LOCAL) {
            val local = try { local.lyrics(track) } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
            if (local != null) { cache.put(track.id, local, clock.now()); return local }
        }
        val cached = cache.get(track.id)
        val age = cached?.let { clock.now() - it.fetchedAt }
        when {
            cached == null -> Unit
            cached.lyrics == null -> if (age!! < NEGATIVE_TTL) return null
            cached.lyrics.isSynced || age!! < PLAIN_RETRY -> return cached.lyrics
        }
        val kind = track.id.kind
        val uploaded = kind == SourceKind.UNTITLED || kind == SourceKind.SOUNDCLOUD || kind == SourceKind.YOUTUBE
        val tracker = kind == SourceKind.TRACKER
        val tidy = tidyLyricsQuery(
            LyricsQuery(
                title = track.title,
                artists = track.artists.map { it.name },
                // A tracker's "album" is an era ("DONDA [V1]"), not something the sites file songs under.
                album = track.album?.title.takeUnless { tracker },
                durationMs = track.durationMs,
                videoId = track.id.sourceId.takeIf { kind == SourceKind.YOUTUBE_MUSIC || kind == SourceKind.YOUTUBE },
            ),
            // Tracker titles "John Legend - Flashlights" name whose song it is, like uploads do.
            uploaded = uploaded || tracker,
        )
        // Uploaders named after the artist ("cartileaks") ask as the artist.
        val q = if (uploaded) tidy.copy(artists = tidy.artists.map { uploaderArtist(it) ?: it }) else tidy
        val found = try {
            online.lyrics(q) ?: if (uploaded || tracker) retries(q, track, kind).firstNotNullOfOrNull { online.lyrics(it) } else null
        } catch (e: CancellationException) { throw e } catch (_: Exception) { return cached?.lyrics }
        val keep = found ?: cached?.lyrics
        cache.put(track.id, keep, clock.now())
        return keep
    }

    /**
     * Unreleased songs, asked again when the first try misses: by the song's other names, then as the artist the title
     * names (or, for untitled, where unreleased Ye lives under fans' names, as Ye). At most [MAX_RETRIES] more asks.
     */
    private fun retries(q: LyricsQuery, track: Track, kind: SourceKind): List<LyricsQuery> = buildList {
        val titles = alternateTitles(q.title)
        titles.forEach { add(q.copy(title = it)) }
        if (kind != SourceKind.TRACKER) {
            val named = (listOf(track.title) + listOfNotNull(track.album?.title) + track.artists.map { it.name }).firstNotNullOfOrNull(::artistNamedIn)
            val who = named ?: "Ye".takeIf { kind == SourceKind.UNTITLED }
            if (who != null && q.artists.none { lyricsArtist(it) == lyricsArtist(who) }) {
                add(q.copy(artists = listOf(who)))
                titles.firstOrNull()?.let { add(q.copy(title = it, artists = listOf(who))) }
            }
        }
    }.distinct().take(MAX_RETRIES)

    private companion object {
        const val MAX_RETRIES = 3
        val NEGATIVE_TTL = 1.days
        val PLAIN_RETRY = 1.days
    }
}
