// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.youtubemusic

import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.api.SearchFilter
import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertTrue

/** Real YouTube: the web search finds uploads, and the iPhone client plays the first one. */
class InnerTubeYouTubeSourceLiveTest {
    @Test fun searchesAndResolves() = runBlocking {
        val source = InnerTubeYouTubeSource(IosClientStreams())
        val songs = source.search("kanye west new body leak", SearchFilter.SONGS).songs
        println(songs.take(5).joinToString("\n") { "${it.id.sourceId}  ${it.title} — ${it.artistNames} (${it.durationMs / 1000}s) ${it.artworkUrl}" })
        assertTrue(songs.size >= 5)
        assertTrue(songs.all { it.title.isNotBlank() && it.durationMs > 0 })
        val stream = songs.firstNotNullOf { runCatching { source.resolveStream(it.id, AudioQuality.HIGH) }.getOrNull() }
        println(stream.url.take(80))
        assertTrue(stream.url.startsWith("https://"))
    }
}
