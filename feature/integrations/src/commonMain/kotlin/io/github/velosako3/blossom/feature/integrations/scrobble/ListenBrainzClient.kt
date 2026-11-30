// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.integrations.scrobble

import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.header
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import kotlinx.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

/** ListenBrainz `submit-listens` with the user's token (pasted in Settings). */
class ListenBrainzClient(
    private val token: suspend () -> String?,
    private val http: HttpClient = blossomHttpClient(),
    private val endpoint: String = "https://api.listenbrainz.org/1/",
) : ScrobbleService {
    override val id = "listenbrainz"
    @kotlin.concurrent.Volatile var hasToken = false
    override val enabled get() = hasToken

    private fun metadata(t: ScrobbleTrack): JsonObject = buildJsonObject {
        put("artist_name", t.artist); put("track_name", t.title)
        t.album?.let { put("release_name", it) }
        putJsonObject("additional_info") {
            put("media_player", "blossom"); put("submission_client", "blossom")
            if (t.durationMs > 0) put("duration_ms", t.durationMs)
        }
    }

    private suspend fun submit(type: String, listen: JsonObject) {
        val body = buildJsonObject { put("listen_type", type); put("payload", buildJsonArray { add(listen) }) }.toString()
        val r = http.post(endpoint + "submit-listens") {
            header("Authorization", "Token ${token() ?: throw IOException("ListenBrainz: no token")}")
            contentType(ContentType.Application.Json)
            setBody(body)
        }
        if (!r.status.isSuccess()) throw IOException("ListenBrainz: HTTP ${r.status.value}")
    }

    override suspend fun nowPlaying(track: ScrobbleTrack) = submit("playing_now", buildJsonObject { put("track_metadata", metadata(track)) })

    override suspend fun scrobble(item: Scrobble) =
        submit("single", buildJsonObject { put("listened_at", item.startedAt.epochSeconds); put("track_metadata", metadata(item.track)) })
}
