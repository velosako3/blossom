// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import io.github.velosako3.blossom.feature.lyrics.LocalLyricsSource
import io.github.velosako3.blossom.feature.lyrics.Lyrics
import io.github.velosako3.blossom.feature.lyrics.LyricsResolver
import io.github.velosako3.blossom.feature.lyrics.OnlineLyrics
import io.github.velosako3.blossom.feature.lyrics.SqlLyricsCache
import io.github.velosako3.blossom.feature.lyrics.bitChordLyrics
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test

/**
 * Lyrics for a sample of full unreleased songs (Ye, Carti, Uzi) through the app's own resolver. Prints what each song
 * gets and how many needed a retry. Live: -PliveTests=true.
 */
class TrackerLyricsLiveTest {
    @Test fun unreleasedLyrics(): Unit = runBlocking {
        val catalog = TrackerCatalog(io.github.velosako3.blossom.source.api.blossomHttpClient(timeoutMs = 120_000), null)
        val artists = catalog.artists()
        val tracks = listOf("Kanye West", "Playboi Carti", "Lil Uzi Vert").flatMap { name ->
            catalog.catalog(artists.first { it.name == name }).songs.filter { it.isFull && !it.edit }.shuffled(kotlin.random.Random(7)).take(8).mapNotNull { it.toTrack() }
        }
        val asks = AtomicInteger()
        val bit = bitChordLyrics()
        val counting = OnlineLyrics { q -> asks.incrementAndGet(); bit.lyrics(q) }
        val resolver = LyricsResolver(counting, LocalLyricsSource { null }, SqlLyricsCache(io.github.velosako3.blossom.core.database.inMemoryDatabase(), "live"), kotlin.time.Clock.System)
        val gate = Semaphore(3)
        val results = tracks.map { t -> async { gate.withPermit { t to runCatching { resolver.resolve(t) }.getOrNull() } } }.awaitAll()
        for ((t, r) in results) println("tracker lyrics: '${t.title}' / ${t.artistNames} -> ${r?.provider ?: "NONE"} ${r?.let { if (it is Lyrics.Plain) "plain" else "synced" } ?: ""}")
        println("tracker lyrics: ${results.count { it.second != null }}/${results.size} found, ${asks.get()} asks")
    }
}
