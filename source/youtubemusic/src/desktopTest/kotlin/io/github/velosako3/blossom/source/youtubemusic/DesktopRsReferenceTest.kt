// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.youtubemusic

import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.source.api.AlbumSummary
import io.github.velosako3.blossom.source.api.ArtistSummary
import io.github.velosako3.blossom.source.api.PlaylistSummary
import java.io.File
import kotlin.test.Test

/** Writes what [YtmParser] makes of every fixture, for the Rust port's tests. Runs only with BLOSSOM_RS_YTM=<file>. */
class DesktopRsReferenceTest {
    private val out = StringBuilder()

    private fun line(vararg parts: Any?) { out.append(parts.joinToString("|") { it?.toString() ?: "-" }.replace("\n", "\\n")).append('\n') }
    private fun of(artists: List<ArtistRef>) = artists.joinToString(";") { "${it.id ?: "-"}=${it.name}" }
    private fun track(t: Track) =
        line("track", t.id, t.title, of(t.artists), t.album?.let { "${it.id ?: "-"}=${it.title}" }, t.durationMs, t.artworkUrl, t.explicit)
    private fun album(a: AlbumSummary) = line("album", a.id, a.title, of(a.artists), a.year, a.artworkUrl)
    private fun artist(a: ArtistSummary) = line("artist", a.id, a.name, a.artworkUrl)
    private fun playlist(p: PlaylistSummary) = line("playlist", p.id, p.title, p.author, p.artworkUrl)
    private fun section(s: HomeSection) {
        line("section", s.title, s.strapline)
        s.items.forEach {
            when (it) {
                is HomeItem.Song -> track(it.track)
                is HomeItem.Album -> album(it.album)
                is HomeItem.Artist -> artist(it.artist)
                is HomeItem.Playlist -> playlist(it.playlist)
            }
        }
    }

    @Test fun parsed() {
        val target = System.getenv("BLOSSOM_RS_YTM") ?: return
        line("# search_songs"); YtmParser.searchSongs(fixture("search_songs")).forEach(::track)
        for (name in listOf("search_songs", "artist", "home")) {
            line("# search $name")
            YtmParser.search(fixture(name)).run { songs.forEach(::track); albums.forEach(::album); artists.forEach(::artist); playlists.forEach(::playlist) }
        }
        line("# home"); YtmParser.home(fixture("home")).forEach(::section)
        line("# album")
        YtmParser.album("MPREb_7ltM34kr0mH", fixture("album")).run { line("page", id, title, of(artists), year, artworkUrl, playlistId); tracks.forEach(::track) }
        line("# artist")
        YtmParser.artist("UCRr1xG_2WIDs18a6cIiCxeA", fixture("artist")).run { line("page", id, name, artworkUrl, description); topSongs.forEach(::track); sections.forEach(::section) }
        line("# playlist")
        YtmParser.playlist("P", fixture("playlist_page1")).run { line("page", id, title, author, artworkUrl, continuation); tracks.forEach(::track) }
        line("# continuation")
        YtmParser.continuationTracks(fixture("playlist_page2")).let { (tracks, next) -> line("page", next); tracks.forEach(::track) }
        line("# next"); YtmParser.watchQueue(fixture("next")).forEach(::track)
        File(target).writeText(out.toString())
    }
}
