// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.unreleased

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.LibraryAdd
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.velosako3.blossom.core.designsystem.components.Artwork
import io.github.velosako3.blossom.core.designsystem.components.GlassButton
import io.github.velosako3.blossom.core.designsystem.components.GlassChip
import io.github.velosako3.blossom.core.designsystem.components.GlassIconButton
import io.github.velosako3.blossom.core.designsystem.components.GlassListItem
import io.github.velosako3.blossom.core.designsystem.components.GlassSheet
import io.github.velosako3.blossom.core.designsystem.components.GlassTextField
import io.github.velosako3.blossom.core.designsystem.components.MediaRow
import io.github.velosako3.blossom.core.designsystem.components.ScrollbarLazyColumn
import io.github.velosako3.blossom.core.designsystem.components.formatDuration
import io.github.velosako3.blossom.core.designsystem.glass.LocalBarsPadding
import io.github.velosako3.blossom.core.designsystem.theme.BlossomTheme
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.feature.unreleased.resources.*
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import io.github.velosako3.blossom.source.trackers.TrackerSong
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource

/** The artists with unreleased catalogues: the ready-made ones first, then every artist on the trackers. */
@Composable
fun UnreleasedScreen(vm: UnreleasedViewModel, onOpenArtist: (String) -> Unit, topBar: @Composable () -> Unit, modifier: Modifier = Modifier) {
    LaunchedEffect(Unit) { vm.loadArtists() }
    val artists by vm.artists.collectAsState()
    var query by rememberSaveable { mutableStateOf("") }
    val colors = BlossomTheme.colors
    val curated = remember { TrackerCatalog.CURATED.map { it.name }.toSet() }
    val list = artists
    val (made, rest) = remember(list, query) {
        val q = query.trim().lowercase()
        (list ?: emptyList()).filter { q.isEmpty() || it.name.lowercase().contains(q) || (it.name == "Kanye West" && "ye".startsWith(q)) }.partition { it.name in curated }
    }
    Column(modifier.fillMaxSize()) {
        topBar()
        ScrollbarLazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(start = 8.dp, end = 8.dp, bottom = 24.dp + LocalBarsPadding.current)) {
            item {
                Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                    Text(stringResource(Res.string.unr_title), style = MaterialTheme.typography.headlineLarge)
                    Text(stringResource(Res.string.unr_subtitle), style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
                    GlassTextField(query, { query = it }, Modifier.fillMaxWidth().padding(top = 12.dp), placeholder = stringResource(Res.string.unr_search_artists), leadingIcon = Icons.Rounded.Search)
                }
            }
            if (list == null) {
                item { Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = colors.accent) } }
            } else {
                if (made.isNotEmpty()) item { SectionLabel(stringResource(Res.string.unr_premade)) }
                items(made, key = { "c:" + it.name }) { a ->
                    GlassListItem(
                        headline = stringResource(Res.string.unr_all_of, displayName(a.name)),
                        supporting = a.name.takeIf { displayName(it) != it },
                        leading = { Icon(Icons.Rounded.LibraryAdd, null, tint = colors.accent, modifier = Modifier.size(28.dp)) },
                        onClick = { onOpenArtist(a.name) },
                    )
                }
                if (rest.isNotEmpty()) item { SectionLabel(stringResource(Res.string.unr_all_artists) + " (${rest.size})") }
                items(rest, key = { "a:" + it.name }) { a -> GlassListItem(headline = a.name, onClick = { onOpenArtist(a.name) }) }
            }
        }
    }
}

/** The names fans use: Kanye West is Ye. */
fun displayName(artist: String): String = if (artist == "Kanye West") "Ye" else artist

@Composable
private fun SectionLabel(text: String) {
    Text(text, style = MaterialTheme.typography.labelLarge, color = BlossomTheme.colors.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp))
}

/**
 * One artist's unreleased songs, by album (era) or as one list, with search, sort and play/shuffle. Rows that can't
 * play (only with "show everything") are dimmed.
 */
@Composable
fun UnreleasedArtistScreen(
    vm: UnreleasedViewModel,
    artist: String,
    onPlay: (tracks: List<Track>, index: Int, shuffle: Boolean) -> Unit,
    onAddToPlaylist: (List<Track>) -> Unit,
    onSaveAsPlaylist: (name: String, tracks: List<Track>) -> Unit,
    onPlayNext: (Track) -> Unit,
    onAddToQueue: (List<Track>) -> Unit,
    topBar: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    val state by remember(artist) { vm.catalog(artist) }.collectAsState()
    val showAll by vm.showAll.collectAsState()
    var byAlbum by rememberSaveable(artist) { mutableStateOf(true) }
    var query by rememberSaveable(artist) { mutableStateOf("") }
    var sort by rememberSaveable(artist) { mutableStateOf(SongSort.TRACKER) }
    var hideEdits by rememberSaveable(artist) { mutableStateOf(false) }
    var expanded by remember(artist) { mutableStateOf(setOf<String>()) }
    var menuFor by remember { mutableStateOf<TrackerSong?>(null) }
    val colors = BlossomTheme.colors
    val saveName = stringResource(Res.string.unr_all_of, displayName(artist))
    Box(modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            topBar()
            when (val s = state) {
                CatalogState.Loading -> Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    CircularProgressIndicator(color = colors.accent)
                    Text(stringResource(Res.string.unr_loading), color = colors.onSurfaceVariant)
                }
                CatalogState.Failed -> Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(Res.string.unr_failed), color = colors.onSurfaceVariant)
                    GlassButton({ vm.refresh(artist) }) { Text(stringResource(Res.string.unr_retry)) }
                }
                is CatalogState.Ready -> {
                    val eras = remember(s.catalog, showAll, query, hideEdits) { visibleEras(s.catalog, showAll, query, hideEdits) }
                    // What plays: the visible songs in the order shown.
                    val shown: List<TrackerSong> = remember(eras, byAlbum, sort) { if (byAlbum) eras.flatMap { it.songs } else eras.flatMap { it.songs }.sortedFor(sort) }
                    val playable = remember(shown) { shown.mapNotNull { song -> song.toTrack()?.let { song to it } } }
                    val indexOf = remember(playable) { playable.withIndex().associate { (i, p) -> p.first to i } }
                    val tracks = remember(playable) { playable.map { it.second } }
                    fun playSong(song: TrackerSong) { indexOf[song]?.let { onPlay(tracks, it, false) } }
                    // Read state here, not inside the lazy content, so the list rebuilds when it changes.
                    val albums = byAlbum
                    val openEras = if (query.isNotBlank()) eras.map { it.name }.toSet() else expanded
                    ScrollbarLazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(start = 8.dp, end = 8.dp, bottom = 24.dp + LocalBarsPadding.current)) {
                        item {
                            Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                                Text(saveName, style = MaterialTheme.typography.headlineMedium)
                                Text(
                                    pluralStringResource(Res.plurals.unr_songs, shown.size, shown.size) + " · " + pluralStringResource(Res.plurals.unr_albums, eras.size, eras.size),
                                    style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant,
                                )
                                Row(Modifier.padding(vertical = 12.dp).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                    GlassButton({ onPlay(tracks, 0, false) }, prominent = true, enabled = tracks.isNotEmpty()) { Icon(Icons.Rounded.PlayArrow, null); Text(stringResource(Res.string.unr_play)) }
                                    GlassButton({ onPlay(tracks, 0, true) }, enabled = tracks.isNotEmpty()) { Icon(Icons.Rounded.Shuffle, null); Text(stringResource(Res.string.unr_shuffle)) }
                                    GlassButton({ onSaveAsPlaylist(if (query.isBlank()) saveName else "$saveName · ${query.trim()}", tracks) }, enabled = tracks.isNotEmpty()) {
                                        Icon(Icons.Rounded.LibraryAdd, null); Text(stringResource(Res.string.unr_save_playlist))
                                    }
                                    GlassIconButton({ vm.refresh(artist) }, Icons.Rounded.Refresh, stringResource(Res.string.unr_refresh))
                                }
                                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    GlassChip(byAlbum, { byAlbum = true }, stringResource(Res.string.unr_by_album))
                                    GlassChip(!byAlbum, { byAlbum = false }, stringResource(Res.string.unr_all_songs))
                                    if (!albums) {
                                        GlassChip(sort == SongSort.TRACKER, { sort = SongSort.TRACKER }, stringResource(Res.string.unr_sort_tracker))
                                        GlassChip(sort == SongSort.NAME, { sort = SongSort.NAME }, stringResource(Res.string.unr_sort_name))
                                        GlassChip(sort == SongSort.LONGEST, { sort = SongSort.LONGEST }, stringResource(Res.string.unr_sort_longest))
                                    }
                                    GlassChip(hideEdits, { hideEdits = !hideEdits }, stringResource(Res.string.unr_no_edits))
                                }
                                GlassTextField(query, { query = it }, Modifier.fillMaxWidth().padding(top = 12.dp), placeholder = stringResource(Res.string.unr_search_songs), leadingIcon = Icons.Rounded.Search)
                                if (!showAll) Text(stringResource(Res.string.unr_full_only_hint), style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant, modifier = Modifier.padding(top = 8.dp))
                                if (shown.isEmpty()) Text(stringResource(Res.string.unr_empty), color = colors.onSurfaceVariant, modifier = Modifier.padding(top = 24.dp))
                            }
                        }
                        val row: @Composable (TrackerSong, Boolean) -> Unit = { song, showEra ->
                            val canPlay = song in indexOf
                            MediaRow(
                                song.title,
                                listOfNotNull(song.era.takeIf { showEra }, song.kind.takeIf { it.isNotEmpty() }, song.quality?.takeIf { it.isNotEmpty() && it != "Not Available" }).joinToString(" · "),
                                song.eraArtworkUrl.takeIf { showEra },
                                trailingText = formatDuration(song.durationMs).takeIf { song.durationMs > 0 },
                                onClick = if (canPlay) ({ playSong(song) }) else null,
                                dimmed = !canPlay,
                                trailing = if (canPlay) ({ GlassIconButton({ menuFor = song }, Icons.Rounded.MoreVert, stringResource(Res.string.unr_more), size = 36.dp, iconSize = 18.dp, glass = false) }) else null,
                            )
                        }
                        if (albums) {
                            eras.forEach { era ->
                                val key = era.name
                                val open = key in openEras
                                item(key = "era:$key") {
                                    GlassListItem(
                                        headline = era.name,
                                        supporting = pluralStringResource(Res.plurals.unr_songs, era.songs.size, era.songs.size),
                                        leading = { Artwork(era.artworkUrl, null, Modifier.size(56.dp), shape = RoundedCornerShape(10.dp)) },
                                        trailing = {
                                            Row(verticalAlignment = Alignment.CenterVertically) {
                                                val first = era.songs.firstOrNull { it in indexOf }
                                                if (first != null) GlassIconButton({
                                                    val albumTracks = era.songs.mapNotNull { indexOf[it]?.let(tracks::get) }
                                                    onPlay(albumTracks, 0, false)
                                                }, Icons.Rounded.PlayArrow, stringResource(Res.string.unr_play_album), size = 36.dp, iconSize = 20.dp, glass = false)
                                                Icon(if (open) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore, null, tint = colors.onSurfaceVariant)
                                            }
                                        },
                                        onClick = { expanded = if (key in expanded) expanded - key else expanded + key },
                                    )
                                }
                                if (open) items(era.songs, key = { "s:$key:" + it.title + it.links.firstOrNull() }) { song -> row(song, false) }
                            }
                        } else {
                            items(shown, key = { "s:" + it.era + ":" + it.title + it.links.firstOrNull() }) { song -> row(song, true) }
                        }
                    }
                }
            }
        }
        GlassSheet(visible = menuFor != null, onDismissRequest = { menuFor = null }) {
            val song = menuFor ?: return@GlassSheet
            val track = song.toTrack() ?: return@GlassSheet
            Text(song.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            listOfNotNull(song.credits, song.notes, song.leakDate?.let { "Leaked $it" }).forEach {
                Text(it, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant, modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp), maxLines = 6)
            }
            GlassListItem(stringResource(Res.string.unr_add_to_playlist), onClick = { menuFor = null; onAddToPlaylist(listOf(track)) })
            GlassListItem(stringResource(Res.string.unr_play_next), onClick = { menuFor = null; onPlayNext(track) })
            GlassListItem(stringResource(Res.string.unr_add_queue), onClick = { menuFor = null; onAddToQueue(listOf(track)) })
        }
    }
}
