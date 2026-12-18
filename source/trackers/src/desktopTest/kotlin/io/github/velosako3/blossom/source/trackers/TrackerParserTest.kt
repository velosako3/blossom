// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.core.model.SourceKind
import kotlinx.serialization.json.Json
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class TrackerParserTest {
    private val sample = Json.parseToJsonElement(
        """
        {"name":"Ye Tracker","eras":[
          {"name":"DONDA [V1]","cover_art":"https://img/donda.jpg","tracks":[
            {"name":{"raw":"✨ Nitrous [V2]\n(prod. Kanye West)","title":"✨ Nitrous [V2]","credits":["(prod. Kanye West)"]},
             "track_length":"3:21","available_length":"OG File","quality":"CD Quality",
             "links":[{"url":"https://pillowcase.su/f/1c9a56f5a295f8080d01b6d2ce14a697"}]},
            {"name":{"raw":"Up From The Ashes","title":"Up From The Ashes"},"available_length":"Snippet",
             "links":[{"url":"https://youtu.be/ze-Bcx39V14?t=276"}]},
            {"name":{"raw":"Wolves [V3]","title":"Wolves [V3]"},"notes":"A fanmade completed mix.","available_length":"Full",
             "links":[{"url":"https://imgur.gg/f/PIN1e9g"}]},
            {"name":{"raw":"Rumoured Song","title":"Rumoured Song"},"available_length":"Rumored","links":[{"url":"https://x.com/a/status/1"}]},
            {"name":{"raw":"[Unknown Reused Songs]","title":"[Unknown Reused Songs]"}}
          ]}]}
        """,
    )

    @Test fun readsErasSongsAndLinks() {
        val eras = TrackerParser.parse(sample, "Kanye West", "ArtistGrid")
        val songs = eras.single().songs
        assertEquals(listOf("Nitrous [V2]", "Up From The Ashes", "Wolves [V3] [Yedit]", "Rumoured Song"), songs.map { it.title })
        val nitrous = songs[0]
        assertEquals("DONDA [V1]", nitrous.era)
        assertEquals(201_000, nitrous.durationMs)
        assertEquals("(prod. Kanye West)", nitrous.credits)
        assertTrue(nitrous.isFull)
        // pillowcase.su was renamed: the link plays through pillows.su
        assertEquals("tk:https://pillows.su/f/1c9a56f5a295f8080d01b6d2ce14a697", nitrous.trackId?.value)
        assertEquals(SourceKind.YOUTUBE, songs[1].trackId?.kind)
        assertFalse(songs[1].isFull)
        assertTrue(songs[2].edit)
        assertNull(songs[3].trackId, "a tweet is not playable")
    }

    @Test fun fanEditsOfOtherArtistsAreMarkedAsSuch() {
        val songs = TrackerParser.parse(sample, "Playboi Carti", "ArtistGrid").single().songs
        assertEquals("Wolves [V3] [Fan Edit]", songs[2].title)
    }

    @Test fun fullKinds() {
        listOf("OG File", "Full", "Full HQ", "Full Lossless", "Tagged", "Stem Bounce", "Self-Bounce").forEach { assertTrue(isFullKind(it), it) }
        listOf("Snippet", "HQ Snippet", "Partial", "Beat Only", "Confirmed", "Rumored", "Lost", "").forEach { assertFalse(isFullKind(it), it) }
    }

    @Test fun lengths() {
        assertEquals(225_000, TrackerParser.parseLength("3:45"))
        assertEquals(3_723_000, TrackerParser.parseLength("1:02:03"))
        assertEquals(0, TrackerParser.parseLength("N/A"))
        assertEquals(0, TrackerParser.parseLength(null))
    }

    @Test fun playableLinks() {
        assertEquals(SourceKind.UNTITLED, trackIdForLink("https://untitled.stream/library/track/abcdefghij12")?.kind)
        assertEquals("untitled:proj1234567/abcdefghij12", trackIdForLink("https://untitled.stream/library/project/proj1234567/track/abcdefghij12")?.value)
        assertEquals(SourceKind.TRACKER, trackIdForLink("https://pixeldrain.com/u/6FnzgMMM")?.kind)
        assertEquals(SourceKind.TRACKER, trackIdForLink("http://music.froste.lol/song/45a8b27e78a1ef66c36d98a7a89c1496/play")?.kind)
        assertEquals(SourceKind.TRACKER, trackIdForLink("https://archive.org/download/item/01%20Song.mp3")?.kind)
        assertNull(trackIdForLink("https://pixeldrain.com/l/abcdef"))
        assertNull(trackIdForLink("https://www.complex.com/music/article"))
        assertNull(trackIdForLink("https://i.ibb.co/42MyTwK/grad.jpg"))
    }

    @Test fun alternatesJoinTheirArtist() {
        val grouped = TrackerCatalog.groupArtists(
            listOf(
                "Kanye West" to "a", "Playboi Carti" to "b", "Playboi Carti [Alt #2]" to "c", "Kanye West (V3 Grailer)" to "d",
                "Kanye West (yetracker.net)" to "yetracker.net", "Juice WRLD [Info]" to "e", "Juice WRLD" to "f", "Slayr [Alt]" to "g",
            ),
        )
        assertEquals(
            listOf(TrackerArtist("Kanye West", listOf("a", "d")), TrackerArtist("Playboi Carti", listOf("b", "c")), TrackerArtist("Juice WRLD", listOf("f")), TrackerArtist("Slayr", listOf("g"))),
            grouped,
        )
    }

    @Test fun theSameSongFromTwoTrackersIsKeptOnce() {
        val a = TrackerParser.parse(sample, "Kanye West", "ArtistGrid")
        val b = listOf(
            TrackerEra(
                "DONDA [V1]", null, null,
                listOf(
                    TrackerSong("Nitrous [V2]", "Kanye West", "DONDA [V1]", kind = "OG File", links = listOf("https://imgur.gg/f/abc"), source = "yetracker.cc"),
                    TrackerSong("New One", "Kanye West", "DONDA [V1]", kind = "Full", links = listOf("https://pillows.su/f/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), source = "yetracker.cc"),
                ),
            ),
            TrackerEra("Archive · Leaks", null, null, listOf(TrackerSong("Wolves", "Kanye West", "Archive · Leaks", kind = "Full", links = listOf("https://archive.org/download/x/wolves.mp3")))),
        )
        val merged = TrackerCatalog.merge(listOf(a, b))
        assertEquals(listOf("DONDA [V1]", "Archive · Leaks"), merged.map { it.name })
        val donda = merged[0].songs
        assertEquals(5, donda.size)
        val nitrous = donda.first { it.title == "Nitrous [V2]" }
        assertEquals(2, nitrous.links.size, "links from both trackers")
        assertEquals("ArtistGrid", nitrous.source)
    }
}
