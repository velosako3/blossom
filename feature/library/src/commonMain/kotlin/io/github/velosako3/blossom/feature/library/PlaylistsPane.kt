// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.Sort
import androidx.compose.material.icons.automirrored.rounded.ViewList
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.CreateNewFolder
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.FolderOff
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.FolderSpecial
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.velosako3.blossom.core.database.LibraryPlaylistSummary
import io.github.velosako3.blossom.core.designsystem.components.GlassButton
import io.github.velosako3.blossom.core.designsystem.components.GlassDialog
import io.github.velosako3.blossom.core.designsystem.components.GlassIconButton
import io.github.velosako3.blossom.core.designsystem.components.GlassListItem
import io.github.velosako3.blossom.core.designsystem.components.GlassSheet
import io.github.velosako3.blossom.core.designsystem.components.GlassTextField
import io.github.velosako3.blossom.core.designsystem.components.scrollbar
import io.github.velosako3.blossom.core.designsystem.glass.LocalBarsPadding
import io.github.velosako3.blossom.core.designsystem.theme.BlossomTheme
import io.github.velosako3.blossom.core.model.PlaylistId
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.feature.library.resources.*
import kotlinx.coroutines.launch
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource

/** What the name dialog is for. */
private sealed interface Naming {
    data class NewFolder(val thenFile: PlaylistId?) : Naming
    data class RenameFolder(val folder: PlaylistFolder) : Naming
    data class Duplicate(val playlist: LibraryPlaylistSummary) : Naming
}

/**
 * Library → Playlists: search, sort, grid or list, pinned playlists first, folders (open one to see and play its
 * playlists), and a ⋮ menu per playlist (play, shuffle, pin, move to folder, duplicate, delete).
 */
@Composable
internal fun PlaylistsPane(
    vm: LibraryViewModel,
    playlists: List<LibraryPlaylistSummary>?,
    onOpenPlaylist: (PlaylistId) -> Unit,
    onPlay: (tracks: List<Track>, index: Int, shuffle: Boolean) -> Unit,
    onCreate: () -> Unit,
    onImport: () -> Unit,
    onOpenUnreleased: (() -> Unit)?,
) {
    val org by vm.organization.collectAsState()
    var query by rememberSaveable { mutableStateOf("") }
    var openFolderId by rememberSaveable { mutableStateOf<String?>(null) }
    var sorting by remember { mutableStateOf(false) }
    var menuFor by remember { mutableStateOf<LibraryPlaylistSummary?>(null) }
    var movingFor by remember { mutableStateOf<LibraryPlaylistSummary?>(null) }
    var folderMenu by remember { mutableStateOf<PlaylistFolder?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    var deleting by remember { mutableStateOf<LibraryPlaylistSummary?>(null) }
    val ui = rememberCoroutineScope()
    val colors = BlossomTheme.colors
    fun playAll(ids: List<PlaylistId>, shuffle: Boolean) = ui.launch { vm.tracksOf(ids).takeIf { it.isNotEmpty() }?.let { onPlay(it, 0, shuffle) } }

    // Everything the grid shows is worked out here, in composition, so the grid rebuilds when any of it changes.
    val all = playlists.orEmpty()
    val shelf = remember(all, org, query) { arrange(all, org, query) }
    val openFolder = org.folders.firstOrNull { it.id == openFolderId }
    val inFolder = remember(all, org, openFolder) { openFolder?.let { f -> arrange(all, org.copy(pinned = emptyList()), "").folders.first { it.first.id == f.id }.second } }
    val searching = query.isNotBlank()
    val showUnreleased = onOpenUnreleased != null && openFolder == null &&
        (!searching || stringResource(Res.string.lib_unreleased).lowercase().contains(query.trim().lowercase()))
    val grid = org.grid
    val labelPinned = stringResource(Res.string.lib_pinned)
    val labelAll = stringResource(Res.string.lib_all_playlists)

    Column(Modifier.fillMaxSize()) {
        if (openFolder == null) {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                GlassTextField(query, { query = it }, Modifier.weight(1f), placeholder = stringResource(Res.string.lib_search_playlists), leadingIcon = Icons.Rounded.Search)
                GlassIconButton({ sorting = true }, Icons.AutoMirrored.Rounded.Sort, stringResource(Res.string.lib_sort))
                GlassIconButton(
                    { vm.organize { it.copy(grid = !it.grid) } },
                    if (grid) Icons.AutoMirrored.Rounded.ViewList else Icons.Rounded.GridView,
                    stringResource(if (grid) Res.string.lib_list else Res.string.lib_grid),
                )
                GlassIconButton({ naming = Naming.NewFolder(null) }, Icons.Rounded.CreateNewFolder, stringResource(Res.string.lib_new_folder))
            }
        } else {
            Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                GlassIconButton({ openFolderId = null }, Icons.AutoMirrored.Rounded.ArrowBack, stringResource(Res.string.lib_back))
                Text(openFolder.name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                GlassIconButton({ folderMenu = openFolder }, Icons.Rounded.MoreVert, stringResource(Res.string.lib_more))
            }
            Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val ids = inFolder.orEmpty().map { it.id }
                GlassButton({ playAll(ids, false) }, prominent = true, enabled = ids.isNotEmpty()) { Icon(Icons.Rounded.PlayArrow, null); Text(stringResource(Res.string.lib_play_all)) }
                GlassButton({ playAll(ids, true) }, enabled = ids.isNotEmpty()) { Icon(Icons.Rounded.Shuffle, null); Text(stringResource(Res.string.lib_shuffle_all)) }
            }
        }

        val state = rememberLazyGridState()
        LazyVerticalGrid(
            if (grid) GridCells.Adaptive(150.dp) else GridCells.Fixed(1),
            Modifier.fillMaxSize().scrollbar(state),
            state,
            contentPadding = PaddingValues(start = 8.dp, end = 8.dp, top = 4.dp, bottom = 24.dp + LocalBarsPadding.current),
            verticalArrangement = Arrangement.spacedBy(if (grid) 12.dp else 0.dp),
            horizontalArrangement = Arrangement.spacedBy(if (grid) 12.dp else 0.dp),
        ) {
            val playlistItem: @Composable (LibraryPlaylistSummary) -> Unit = { p ->
                PlaylistTile(p, grid, pinned = org.isPinned(p.id), onClick = { onOpenPlaylist(p.id) }, onMore = { menuFor = p })
            }
            if (openFolder != null) {
                val inside = inFolder.orEmpty()
                if (inside.isEmpty()) wide("folder-empty") { Hint(stringResource(Res.string.lib_folder_empty)) }
                items(inside, key = { "p:" + it.id.value }) { playlistItem(it) }
                return@LazyVerticalGrid
            }
            if (showUnreleased) item(key = "unreleased") {
                Tile(
                    stringResource(Res.string.lib_unreleased), stringResource(Res.string.lib_unreleased_hint), grid,
                    art = { size -> FolderArt(Icons.Rounded.FolderSpecial, size) }, onClick = onOpenUnreleased!!,
                )
            }
            if (playlists != null && playlists.isEmpty()) wide("empty") { EmptyLibrary(onCreate, onImport) }
            if (shelf.pinned.isNotEmpty()) {
                wide("pinned-label") { SectionLabel(labelPinned) }
                items(shelf.pinned, key = { "pin:" + it.id.value }) { playlistItem(it) }
            }
            if (shelf.pinned.isNotEmpty() && (shelf.folders.isNotEmpty() || shelf.rest.isNotEmpty())) wide("all-label") { SectionLabel(labelAll) }
            items(shelf.folders, key = { "f:" + it.first.id }) { (folder, inside) ->
                Tile(
                    folder.name, pluralStringResource(Res.plurals.lib_folder_count, inside.size, inside.size), grid,
                    art = { size -> FolderArt(Icons.Rounded.Folder, size, inside.flatMap { it.artworkUrls.take(1) }) },
                    onClick = { query = ""; openFolderId = folder.id },
                    onMore = { folderMenu = folder },
                )
            }
            items(shelf.rest, key = { "p:" + it.id.value }) { playlistItem(it) }
            if (searching && shelf.pinned.isEmpty() && shelf.folders.isEmpty() && shelf.rest.isEmpty()) wide("no-match") { Hint(stringResource(Res.string.lib_no_match)) }
        }
    }

    GlassSheet(sorting, { sorting = false }) {
        Text(stringResource(Res.string.lib_sort), style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
        for ((sort, label) in SORT_LABELS) {
            GlassListItem(
                stringResource(label), modifier = Modifier.padding(horizontal = 8.dp),
                trailing = { if (org.sort == sort) Icon(Icons.Rounded.Check, null, tint = colors.accent) },
                onClick = { sorting = false; vm.organize { it.copy(sort = sort) } },
            )
        }
    }

    GlassSheet(menuFor != null, { menuFor = null }) {
        val p = menuFor ?: return@GlassSheet
        val pinned = org.isPinned(p.id)
        Text(p.name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
        MenuItem(Res.string.lib_play, Icons.Rounded.PlayArrow) { menuFor = null; playAll(listOf(p.id), false) }
        MenuItem(Res.string.lib_shuffle, Icons.Rounded.Shuffle) { menuFor = null; playAll(listOf(p.id), true) }
        MenuItem(if (pinned) Res.string.lib_unpin else Res.string.lib_pin, Icons.Rounded.PushPin) { menuFor = null; vm.organize { it.togglePin(p.id) } }
        MenuItem(Res.string.lib_move_folder, Icons.Rounded.FolderOpen) { menuFor = null; movingFor = p }
        MenuItem(Res.string.lib_duplicate, Icons.Rounded.ContentCopy) { menuFor = null; naming = Naming.Duplicate(p) }
        MenuItem(Res.string.pl_delete, Icons.Rounded.Delete) { menuFor = null; deleting = p }
    }

    GlassSheet(movingFor != null, { movingFor = null }) {
        val p = movingFor ?: return@GlassSheet
        val current = org.folderOf(p.id)
        Text(stringResource(Res.string.lib_move_folder), style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
        MenuItem(Res.string.lib_new_folder, Icons.Rounded.CreateNewFolder) { movingFor = null; naming = Naming.NewFolder(p.id) }
        if (current != null) MenuItem(Res.string.lib_out_of_folder, Icons.Rounded.FolderOff) { movingFor = null; vm.organize { it.moveTo(p.id, null) } }
        for (f in org.folders) {
            GlassListItem(
                f.name, modifier = Modifier.padding(horizontal = 8.dp),
                leading = { Icon(Icons.Rounded.Folder, null) },
                trailing = { if (f.id == current?.id) Icon(Icons.Rounded.Check, null, tint = colors.accent) },
                onClick = { movingFor = null; vm.organize { it.moveTo(p.id, f.id) } },
            )
        }
    }

    GlassSheet(folderMenu != null, { folderMenu = null }) {
        val f = folderMenu ?: return@GlassSheet
        val ids = remember(all, f) { all.filter { it.id.value in f.playlists }.map { it.id } }
        Text(f.name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
        MenuItem(Res.string.lib_play_all, Icons.Rounded.PlayArrow) { folderMenu = null; playAll(ids, false) }
        MenuItem(Res.string.lib_shuffle_all, Icons.Rounded.Shuffle) { folderMenu = null; playAll(ids, true) }
        MenuItem(Res.string.lib_rename_folder, Icons.Rounded.Edit) { folderMenu = null; naming = Naming.RenameFolder(f) }
        GlassListItem(
            stringResource(Res.string.lib_delete_folder), supporting = stringResource(Res.string.lib_delete_folder_hint), modifier = Modifier.padding(horizontal = 8.dp),
            leading = { Icon(Icons.Rounded.Delete, null) },
            onClick = { folderMenu = null; if (openFolderId == f.id) openFolderId = null; vm.organize { it.deleteFolder(f.id) } },
        )
    }

    when (val n = naming) {
        null -> Unit
        is Naming.NewFolder -> {
            val default = stringResource(Res.string.lib_folder_default)
            NameDialog(stringResource(Res.string.lib_new_folder), "", stringResource(Res.string.create_ok), { naming = null }) { name ->
                naming = null
                val id = vm.newFolder(name.ifBlank { default })
                n.thenFile?.let { p -> vm.organize { it.moveTo(p, id) } }
            }
        }
        is Naming.RenameFolder -> NameDialog(stringResource(Res.string.lib_rename_folder), n.folder.name, stringResource(Res.string.lib_save), { naming = null }) { name ->
            naming = null
            if (name.isNotBlank()) vm.organize { it.renameFolder(n.folder.id, name) }
        }
        is Naming.Duplicate -> {
            val copyName = stringResource(Res.string.lib_copy_name, n.playlist.name)
            NameDialog(stringResource(Res.string.lib_duplicate), copyName, stringResource(Res.string.create_ok), { naming = null }) { name ->
                naming = null
                vm.duplicate(n.playlist.id, name.ifBlank { copyName })
            }
        }
    }

    deleting?.let { p ->
        GlassDialog(
            onDismissRequest = { deleting = null },
            title = stringResource(Res.string.pl_delete_title),
            text = p.name + "\n" + stringResource(Res.string.pl_delete_text),
            confirmButton = { GlassButton({ deleting = null; vm.delete(p.id) }, prominent = true) { Text(stringResource(Res.string.pl_delete)) } },
            dismissButton = { GlassButton({ deleting = null }) { Text(stringResource(Res.string.pl_cancel)) } },
        )
    }
}

private val SORT_LABELS: List<Pair<PlaylistSort, StringResource>> = listOf(
    PlaylistSort.OLDEST to Res.string.lib_sort_oldest,
    PlaylistSort.NEWEST to Res.string.lib_sort_newest,
    PlaylistSort.UPDATED to Res.string.lib_sort_updated,
    PlaylistSort.NAME to Res.string.lib_sort_name,
    PlaylistSort.SIZE to Res.string.lib_sort_size,
)

private fun LazyGridScope.wide(key: String, content: @Composable () -> Unit) = item(key = key, span = { GridItemSpan(maxLineSpan) }) { content() }

@Composable
private fun SectionLabel(text: String) =
    Text(text, style = MaterialTheme.typography.labelLarge, color = BlossomTheme.colors.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp))

@Composable
private fun Hint(text: String) =
    Text(text, style = MaterialTheme.typography.bodyMedium, color = BlossomTheme.colors.onSurfaceVariant, modifier = Modifier.padding(horizontal = 12.dp, vertical = 24.dp))

@Composable
private fun MenuItem(label: StringResource, icon: androidx.compose.ui.graphics.vector.ImageVector, onClick: () -> Unit) =
    GlassListItem(stringResource(label), modifier = Modifier.padding(horizontal = 8.dp), leading = { Icon(icon, null) }, onClick = onClick)

@Composable
private fun PlaylistTile(p: LibraryPlaylistSummary, grid: Boolean, pinned: Boolean, onClick: () -> Unit, onMore: () -> Unit) = Tile(
    p.name, pluralStringResource(Res.plurals.lib_songs, p.entryCount, p.entryCount), grid,
    art = { size -> PlaylistArtwork(p.artworkUrls, size = size) }, onClick = onClick, onMore = onMore, pinned = pinned,
)

/** A row in list view, a card in grid view. */
@Composable
private fun Tile(
    title: String,
    subtitle: String,
    grid: Boolean,
    art: @Composable (androidx.compose.ui.unit.Dp) -> Unit,
    onClick: () -> Unit,
    onMore: (() -> Unit)? = null,
    pinned: Boolean = false,
) {
    val colors = BlossomTheme.colors
    val trailing: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (pinned) Icon(Icons.Rounded.PushPin, null, tint = colors.accent, modifier = Modifier.size(16.dp))
            if (onMore != null) GlassIconButton(onMore, Icons.Rounded.MoreVert, stringResource(Res.string.lib_more), size = 36.dp, iconSize = 18.dp, glass = false)
        }
    }
    if (!grid) {
        GlassListItem(title, supporting = subtitle, leading = { art(48.dp) }, trailing = trailing, onClick = onClick)
        return
    }
    Column(Modifier.clip(RoundedCornerShape(12.dp)).clickable(onClick = onClick).padding(4.dp)) {
        BoxWithConstraints(Modifier.fillMaxWidth()) { art(maxWidth) }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 6.dp)) {
            Column(Modifier.weight(1f).padding(start = 4.dp)) {
                Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(subtitle, style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            trailing()
        }
    }
}

/** A folder's picture: its first playlists' covers when it has four, else the icon on an accent wash. */
@Composable
private fun FolderArt(icon: androidx.compose.ui.graphics.vector.ImageVector, size: androidx.compose.ui.unit.Dp, covers: List<String> = emptyList()) {
    if (covers.size >= 4) { PlaylistArtwork(covers.take(4), size = size); return }
    Box(
        Modifier.size(size).background(BlossomTheme.colors.accent.copy(alpha = 0.18f), RoundedCornerShape(if (size > 100.dp) 20.dp else 8.dp)),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, null, tint = BlossomTheme.colors.accent, modifier = Modifier.size(size / 2.2f)) }
}
