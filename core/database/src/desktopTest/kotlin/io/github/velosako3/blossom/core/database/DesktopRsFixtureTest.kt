// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.database

import io.github.velosako3.blossom.core.model.AlbumRef
import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.EntryStatus
import io.github.velosako3.blossom.core.model.PlayEvent
import io.github.velosako3.blossom.core.model.PlaylistOrigin
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.sync.HybridLogicalClock
import kotlinx.coroutines.test.runTest
import java.io.File
import java.sql.DriverManager
import kotlin.io.path.createTempDirectory
import kotlin.test.Test
import kotlin.time.Instant

/**
 * Writes the database the Rust desktop app's tests read (`desktop-rs/crates/library/testdata/kotlin.db`), with one of
 * every operation. Runs only when BLOSSOM_RS_FIXTURE names the file to write.
 */
class DesktopRsFixtureTest {
    @Test fun writeFixture() = runTest {
        val file = System.getenv("BLOSSOM_RS_FIXTURE")?.let(::File) ?: return@runTest
        file.delete()
        val clock = OffsetClock(kotlin.time.Duration.ZERO)
        val folder = createTempDirectory("blossom-fixture").toFile()
        val live = File(folder, "blossom.db")
        val db = fileDatabase(live)
        val log = SqlOpLog(db, "kotlin-device", HybridLogicalClock("kotlin-device", clock))
        val commands = LibraryCommands(log, LibraryProjector(db), db, clock)
        val repo = SqlLibraryRepository(db)
        val full = sampleTrack(1).copy(
            title = "Ünï \"code\" 🌸 / \\ \u0001", artists = listOf(ArtistRef("UC1", "A"), ArtistRef(null, "B")),
            album = AlbumRef("MPRE1", "Album"), artworkUrl = "https://example.com/a.jpg?x=1&y=2", explicit = true,
        )
        val id = commands.createPlaylist("Gym", "desc", PlaylistOrigin(SourceKind.YOUTUBE_MUSIC, "YOUTUBE_MUSIC", "https://example.com/list"))
        clock.tick()
        val entries = commands.addEntries(id, listOf(NewEntry(full, EntryStatus.MATCHED, "t", "a", 0.87f), newEntry(2), NewEntry(null, EntryStatus.UNAVAILABLE, "gone", "who", 1f)))
        commands.moveEntry(id, entries[1], 0)
        commands.replaceEntryTrack(id, entries[2], sampleTrack(3).copy(durationMs = 0), EntryStatus.UNCERTAIN)
        val removed = commands.addEntries(id, listOf(newEntry(9)), atIndex = 1)
        commands.removeEntry(id, removed.single())
        clock.tick()
        commands.renamePlaylist(id, "Gym 2")
        commands.setDescription(id, null)
        commands.deletePlaylist(commands.createPlaylist("Deleted"))
        commands.like(full)
        commands.like(sampleTrack(4))
        commands.unlike(sampleTrack(4).id)
        commands.recordPlay(PlayEvent("play-1", full, Instant.fromEpochMilliseconds(1_800_000_000_120), 31_000, true, "kotlin-device"))
        commands.recordPlay(PlayEvent("play-2", full, Instant.fromEpochMilliseconds(1_800_000_001_000), 5, false, "kotlin-device"))
        commands.changeSetting("ui.theme", "\"DARK\"")
        repo.rememberLength(sampleTrack(3).id, 201_000)
        // One file, without the write-ahead log.
        DriverManager.getConnection("jdbc:sqlite:$live").use { c -> c.createStatement().use { it.execute("VACUUM INTO '$file'") } }
        folder.deleteRecursively()
    }
}
