// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.api.MusicSource
import io.github.velosako3.blossom.source.api.SearchFilter
import io.github.velosako3.blossom.source.api.SearchResults
import io.github.velosako3.blossom.source.api.StreamInfo

/**
 * Plays `tk:<link>` tracks: unreleased songs from the trackers, straight from the file host. Their names, artists
 * and eras come with the track when it's added (from [TrackerCatalog]), so there is nothing to look up here.
 */
class TrackerSource(private val hosts: TrackerHosts) : MusicSource {
    override val kind = SourceKind.TRACKER
    override suspend fun search(query: String, filter: SearchFilter): SearchResults = SearchResults.Empty
    override suspend fun track(id: TrackId): Track? = null
    override suspend fun resolveStream(id: TrackId, quality: AudioQuality): StreamInfo = hosts.resolve(id.sourceId)
}
