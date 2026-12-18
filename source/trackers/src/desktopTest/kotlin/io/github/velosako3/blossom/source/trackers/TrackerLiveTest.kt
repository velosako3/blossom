// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import kotlinx.coroutines.runBlocking
import okio.Path.Companion.toOkioPath
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertTrue

/** The real trackers and file hosts. Live: -PliveTests=true. */
class TrackerLiveTest {
    private val http = blossomHttpClient(timeoutMs = 120_000)
    private val catalog = TrackerCatalog(http, Files.createTempDirectory("trackers").toFile().toOkioPath())
    private val source = TrackerSource(TrackerHosts(http))

    @Test fun catalogues() = runBlocking {
        val artists = catalog.artists()
        println("live artists: ${artists.size}, first ${artists.take(6).map { it.name }}")
        assertTrue(artists.size > 100)
        for (name in listOf("Playboi Carti", "Chief Keef", "Kanye West")) {
            val t0 = System.currentTimeMillis()
            val c = catalog.catalog(artists.first { it.name == name })
            val songs = c.songs
            val full = songs.filter { it.isFull && it.trackId != null }
            val bySource = songs.groupingBy { it.source }.eachCount()
            val hosts = full.groupingBy { it.trackId!!.kind.name + ":" + hostOf(it.trackId!!.sourceId.takeIf { s -> s.startsWith("http") } ?: "x://x") }.eachCount()
            println("live $name: ${c.eras.size} eras, ${songs.size} songs, ${full.size} full+playable, edits ${songs.count { it.edit }}, ${System.currentTimeMillis() - t0} ms, sources $bySource, hosts $hosts")
            println("live $name eras: ${c.eras.take(8).map { it.name + "(" + it.songs.size + ")" }} … ${c.eras.takeLast(3).map { it.name }}")
            assertTrue(full.size > 50, name)
        }
    }

    @Test fun streamsFromEveryHost() = runBlocking {
        val links = listOf(
            "https://pillows.su/f/1c9a56f5a295f8080d01b6d2ce14a697",
            "https://imgur.gg/f/PIN1e9g",
            "https://pixeldrain.com/u/6FnzgMMM",
            "https://pixeldrain.com/d/fF1uN4LU",
            "https://archive.org/download/so-help-me-god_202503/12.-%20FML.mp3",
        )
        for (l in links) {
            val id = trackIdForLink(l)!!
            check(id.kind == SourceKind.TRACKER)
            val s = source.resolveStream(id, AudioQuality.HIGH)
            val r = http.get(s.url) { header("Range", "bytes=0-1023"); s.headers.forEach { (k, v) -> header(k, v) } }
            println("live stream $l -> ${r.status.value} ${r.headers["Content-Type"]} ${r.headers["Content-Range"]}")
            assertTrue(r.status.value in 200..299, l)
        }
    }
}
