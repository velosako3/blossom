// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.database

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals

class TrackLengthTest {
    @Test fun aLengthLearntOnFirstPlayShowsInLists() = runTest {
        val d = Device("a")
        val unknown = sampleTrack(1).copy(durationMs = 0)
        d.commands.like(unknown)
        val p = d.commands.createPlaylist("Leaks")
        d.commands.addEntries(p, listOf(NewEntry(unknown, io.github.velosako3.blossom.core.model.EntryStatus.MATCHED, "Song 1", "Artist 1", null)))
        assertEquals(0, d.repo.liked().first().single().durationMs)

        d.repo.rememberLength(unknown.id, 201_000)

        assertEquals(201_000, d.repo.liked().first().single().durationMs)
        assertEquals(201_000, d.repo.playlist(p).first()!!.entries.single().track!!.durationMs)
    }

    @Test fun aKnownLengthIsKept() = runTest {
        val d = Device("a")
        val t = sampleTrack(2)
        d.commands.like(t)
        d.repo.rememberLength(t.id, 1_000)
        assertEquals(180_000, d.repo.liked().first().single().durationMs)
    }
}
