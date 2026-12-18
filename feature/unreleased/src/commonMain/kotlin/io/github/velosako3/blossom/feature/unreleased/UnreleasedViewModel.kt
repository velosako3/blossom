// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.unreleased

import io.github.velosako3.blossom.source.trackers.ArtistCatalog
import io.github.velosako3.blossom.source.trackers.TrackerArtist
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import io.github.velosako3.blossom.source.trackers.TrackerEra
import io.github.velosako3.blossom.source.trackers.TrackerSong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

sealed interface CatalogState {
    data object Loading : CatalogState
    data class Ready(val catalog: ArtistCatalog) : CatalogState
    data object Failed : CatalogState
}

/** The unreleased catalogues: the artist list and each artist's songs, loaded on demand and kept for the session. */
class UnreleasedViewModel(
    private val catalog: TrackerCatalog,
    /** Settings → "Show snippets and partial songs"; off shows full songs only. */
    val showAll: StateFlow<Boolean>,
    private val scope: CoroutineScope,
) {
    private val _artists = MutableStateFlow<List<TrackerArtist>?>(null)
    val artists: StateFlow<List<TrackerArtist>?> = _artists.asStateFlow()
    private val states = mutableMapOf<String, MutableStateFlow<CatalogState>>()

    fun loadArtists() {
        if (_artists.value != null) return
        scope.launch(Dispatchers.Default) { _artists.value = runCatching { catalog.artists() }.getOrDefault(TrackerCatalog.CURATED) }
    }

    fun catalog(name: String): StateFlow<CatalogState> = states.getOrPut(name) {
        MutableStateFlow<CatalogState>(CatalogState.Loading).also { load(name, it, refresh = false) }
    }

    fun refresh(name: String) {
        val state = states.getOrPut(name) { MutableStateFlow(CatalogState.Loading) }
        load(name, state, refresh = true)
    }

    private fun load(name: String, into: MutableStateFlow<CatalogState>, refresh: Boolean) {
        if (!refresh && into.value is CatalogState.Ready) return
        if (into.value !is CatalogState.Ready) into.value = CatalogState.Loading
        scope.launch(Dispatchers.Default) {
            val artist = artistNamed(name)
            into.value = try {
                CatalogState.Ready(catalog.catalog(artist, refresh))
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                (into.value as? CatalogState.Ready) ?: CatalogState.Failed
            }
        }
    }

    private suspend fun artistNamed(name: String): TrackerArtist =
        (_artists.value ?: runCatching { catalog.artists() }.getOrNull()?.also { _artists.value = it } ?: TrackerCatalog.CURATED)
            .firstOrNull { it.name == name } ?: TrackerCatalog.CURATED.firstOrNull { it.name == name } ?: TrackerArtist(name, emptyList())
}

enum class SongSort { TRACKER, NAME, LONGEST }

/**
 * What a catalogue shows: full, playable songs unless [showAll]; songs matching [query] (title, album, credits);
 * edits hidden when [hideEdits]. Eras left empty drop out.
 */
fun visibleEras(catalog: ArtistCatalog, showAll: Boolean, query: String, hideEdits: Boolean = false): List<TrackerEra> {
    val q = query.trim().lowercase()
    return catalog.eras.mapNotNull { era ->
        val eraMatches = q.isNotEmpty() && era.name.lowercase().contains(q)
        val songs = era.songs.filter { s ->
            (showAll || (s.isFull && s.trackId != null)) &&
                (!hideEdits || !s.edit) &&
                (q.isEmpty() || eraMatches || s.title.lowercase().contains(q) || s.credits?.lowercase()?.contains(q) == true)
        }
        songs.takeIf { it.isNotEmpty() }?.let { era.copy(songs = it) }
    }
}

fun List<TrackerSong>.sortedFor(sort: SongSort): List<TrackerSong> = when (sort) {
    SongSort.TRACKER -> this
    SongSort.NAME -> sortedBy { it.title.lowercase() }
    SongSort.LONGEST -> sortedByDescending { it.durationMs }
}
