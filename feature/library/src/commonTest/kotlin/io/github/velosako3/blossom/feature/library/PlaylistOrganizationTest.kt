// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.library

import io.github.velosako3.blossom.core.database.LibraryPlaylistSummary
import io.github.velosako3.blossom.core.model.PlaylistId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class PlaylistOrganizationTest {
    private fun p(id: String, name: String, count: Int = 1, created: Long = 0, updated: Long = 0) =
        LibraryPlaylistSummary(PlaylistId(id), name, count, emptyList(), null, createdAt = created, updatedAt = updated)

    private val all = listOf(
        p("a", "Chill", 10, created = 1, updated = 50),
        p("b", "anthems", 30, created = 2, updated = 10),
        p("c", "Drive", 5, created = 3, updated = 99),
        p("d", "Gym", 20, created = 4, updated = 20),
    )
    private fun ids(list: List<LibraryPlaylistSummary>) = list.map { it.id.value }

    @Test fun sorts() {
        fun sorted(s: PlaylistSort) = ids(arrange(all, PlaylistOrganization(sort = s), "").rest)
        assertEquals(listOf("a", "b", "c", "d"), sorted(PlaylistSort.OLDEST))
        assertEquals(listOf("d", "c", "b", "a"), sorted(PlaylistSort.NEWEST))
        assertEquals(listOf("c", "a", "d", "b"), sorted(PlaylistSort.UPDATED))
        assertEquals(listOf("b", "a", "c", "d"), sorted(PlaylistSort.NAME), "case doesn't matter")
        assertEquals(listOf("b", "d", "a", "c"), sorted(PlaylistSort.SIZE))
    }

    @Test fun pinnedComeFirstInPinOrderAndFoldersHoldTheirOwn() {
        val org = PlaylistOrganization()
            .togglePin(PlaylistId("d")).togglePin(PlaylistId("b"))
            .newFolder("f1", "Moods").moveTo(PlaylistId("a"), "f1").moveTo(PlaylistId("c"), "f1")
        val shelf = arrange(all, org, "")
        assertEquals(listOf("d", "b"), ids(shelf.pinned))
        assertEquals(listOf("Moods" to listOf("a", "c")), shelf.folders.map { (f, ps) -> f.name to ids(ps) })
        assertEquals(emptyList(), ids(shelf.rest), "pinned and filed playlists aren't repeated")
        assertEquals(org, org.togglePin(PlaylistId("x")).togglePin(PlaylistId("x")))
    }

    @Test fun movingBetweenFoldersAndDeletingAFolder() {
        val org = PlaylistOrganization().newFolder("f1", "One").newFolder("f2", "Two")
            .moveTo(PlaylistId("a"), "f1").moveTo(PlaylistId("a"), "f2")
        assertEquals(listOf(emptyList(), listOf("a")), org.folders.map { it.playlists })
        assertEquals("f2", org.folderOf(PlaylistId("a"))?.id)
        val out = org.moveTo(PlaylistId("a"), null)
        assertNull(out.folderOf(PlaylistId("a")))
        val gone = org.deleteFolder("f2")
        assertEquals(listOf("One"), gone.folders.map { it.name })
        assertEquals(listOf("a", "b", "c", "d"), ids(arrange(all, gone, "").rest), "a folder's playlists return to the top")
        assertEquals("Renamed", org.renameFolder("f1", "Renamed").folders.first().name)
    }

    @Test fun searchIsFlatAndFindsFiledPlaylists() {
        val org = PlaylistOrganization().newFolder("f1", "Moods").moveTo(PlaylistId("a"), "f1").togglePin(PlaylistId("c"))
        val shelf = arrange(all, org, "  dRi ")
        assertEquals(listOf("c"), ids(shelf.pinned + shelf.rest))
        assertEquals(listOf("a"), ids(arrange(all, org, "chill").rest))
        assertEquals(listOf("Moods"), arrange(all, org, "moo").folders.map { it.first.name }, "folders match by name")
    }

    @Test fun deletedPlaylistsDropOutAndItSurvivesARoundTrip() {
        val org = PlaylistOrganization(sort = PlaylistSort.NAME, grid = true).togglePin(PlaylistId("gone")).newFolder("f1", "F").moveTo(PlaylistId("gone"), "f1")
        assertEquals(emptyList(), arrange(all, org, "").pinned)
        assertEquals(listOf(emptyList()), arrange(all, org, "").folders.map { it.second })
        assertEquals(org, PlaylistOrganization.parse(org.encode()))
        assertNull(PlaylistOrganization.parse("not json"))
    }
}
