// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.player.StreamResolver
import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import io.github.velosako3.blossom.source.trackers.TrackerHosts
import io.github.velosako3.blossom.source.trackers.TrackerSource
import kotlinx.coroutines.runBlocking
import java.net.HttpURLConnection
import java.net.URI
import kotlin.test.Test
import kotlin.test.assertTrue

/**
 * Unreleased songs play the way the app plays them: catalogue → Track → StreamResolver (with the TRACKER source, as
 * the platform graphs wire it) → the first bytes of audio. Live: -PliveTests=true.
 */
class TrackerPlaybackLiveTest {
    @Test fun unreleasedSongsResolveToAudio(): Unit = runBlocking {
        val http = io.github.velosako3.blossom.source.api.blossomHttpClient(timeoutMs = 120_000)
        val catalog = TrackerCatalog(http, null)
        val resolver = StreamResolver(mapOf(SourceKind.TRACKER to TrackerSource(TrackerHosts(http))), kotlin.time.Clock.System)
        val artists = catalog.artists()
        var ok = 0
        var tried = 0
        for (name in listOf("Kanye West", "Chief Keef", "Lil Uzi Vert")) {
            val songs = catalog.catalog(artists.first { it.name == name }).songs.filter { it.isFull }.mapNotNull { it.toTrack() }
                .filter { it.id.kind == SourceKind.TRACKER }.shuffled(kotlin.random.Random(3)).take(3)
            for (t in songs) {
                tried++
                val result = runCatching {
                    val s = resolver.resolve(t, AudioQuality.HIGH)
                    val c = URI(s.url).toURL().openConnection() as HttpURLConnection
                    s.headers.forEach { (k, v) -> c.setRequestProperty(k, v) }
                    c.setRequestProperty("Range", "bytes=0-1023")
                    c.connectTimeout = 20_000; c.readTimeout = 20_000
                    c.responseCode.also { c.disconnect() }
                }
                println("tracker play: $name '${t.title}' -> ${result.getOrElse { "ERR ${it.message?.take(80)}" }}")
                if (result.getOrNull() in listOf(200, 206)) ok++
            }
        }
        println("tracker play: $ok/$tried streamed")
        assertTrue(ok >= tried - 2, "most unreleased songs should stream")
    }
}
