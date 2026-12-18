// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.library

import io.github.velosako3.blossom.core.database.LibraryPlaylistSummary
import io.github.velosako3.blossom.core.model.PlaylistId
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** How Library → Playlists is ordered. */
@Serializable
enum class PlaylistSort { OLDEST, NEWEST, UPDATED, NAME, SIZE }

@Serializable
data class PlaylistFolder(val id: String, val name: String, val playlists: List<String> = emptyList())

/**
 * The user's arrangement of their playlists: pins (in pin order), folders, sort and grid/list. A playlist sits in at
 * most one folder. Stored as JSON in a preference that syncs between devices; ids of deleted playlists are left in
 * and ignored ([arrange]).
 */
@Serializable
data class PlaylistOrganization(
    val pinned: List<String> = emptyList(),
    val folders: List<PlaylistFolder> = emptyList(),
    val sort: PlaylistSort = PlaylistSort.OLDEST,
    val grid: Boolean = false,
) {
    fun isPinned(id: PlaylistId) = id.value in pinned
    fun togglePin(id: PlaylistId) = copy(pinned = if (isPinned(id)) pinned - id.value else pinned + id.value)
    fun folderOf(id: PlaylistId): PlaylistFolder? = folders.firstOrNull { id.value in it.playlists }
    fun newFolder(id: String, name: String) = copy(folders = folders + PlaylistFolder(id, name.trim()))
    fun renameFolder(id: String, name: String) = copy(folders = folders.map { if (it.id == id) it.copy(name = name.trim()) else it })
    fun deleteFolder(id: String) = copy(folders = folders.filterNot { it.id == id })

    /** Files [id] in [folderId], out of any other folder; null takes it out of folders. */
    fun moveTo(id: PlaylistId, folderId: String?) = copy(
        folders = folders.map { f ->
            val without = f.playlists - id.value
            if (f.id == folderId) f.copy(playlists = without + id.value) else f.copy(playlists = without)
        },
    )

    /** Drops [id] everywhere (the playlist was deleted). */
    fun forget(id: PlaylistId) = copy(pinned = pinned - id.value, folders = folders.map { it.copy(playlists = it.playlists - id.value) })

    fun encode(): String = json.encodeToString(serializer(), this)

    companion object {
        private val json = Json { ignoreUnknownKeys = true }
        fun parse(raw: String): PlaylistOrganization? = try { json.decodeFromString(serializer(), raw) } catch (_: Exception) { null }
    }
}

/** What Playlists shows: pinned first, then folders with their playlists, then everything else, each sorted. */
data class PlaylistShelf(
    val pinned: List<LibraryPlaylistSummary>,
    val folders: List<Pair<PlaylistFolder, List<LibraryPlaylistSummary>>>,
    val rest: List<LibraryPlaylistSummary>,
)

/** [all] arranged by [org]. A search ([query]) is flat: matching playlists (pinned first) and folders matching by name. */
fun arrange(all: List<LibraryPlaylistSummary>, org: PlaylistOrganization, query: String): PlaylistShelf {
    val byId = all.associateBy { it.id.value }
    val sorted = all.sortedWith(org.sort.comparator)
    val pinned = org.pinned.mapNotNull { byId[it] }
    val q = query.trim().lowercase()
    if (q.isNotEmpty()) {
        val hits = sorted.filter { it.name.lowercase().contains(q) }
        val folders = org.folders.filter { it.name.lowercase().contains(q) }.map { f -> f to sorted.filter { it.id.value in f.playlists } }
        return PlaylistShelf(pinned.filter { it in hits }, folders, hits.filterNot { org.isPinned(it.id) })
    }
    val filed = org.folders.flatMapTo(HashSet()) { it.playlists }
    return PlaylistShelf(
        pinned,
        org.folders.map { f -> f to sorted.filter { it.id.value in f.playlists } },
        sorted.filterNot { org.isPinned(it.id) || it.id.value in filed },
    )
}

private val PlaylistSort.comparator: Comparator<LibraryPlaylistSummary>
    get() = when (this) {
        PlaylistSort.OLDEST -> compareBy { it.createdAt }
        PlaylistSort.NEWEST -> compareByDescending { it.createdAt }
        PlaylistSort.UPDATED -> compareByDescending { it.updatedAt }
        PlaylistSort.NAME -> compareBy { it.name.lowercase() }
        PlaylistSort.SIZE -> compareByDescending { it.entryCount }
    }
