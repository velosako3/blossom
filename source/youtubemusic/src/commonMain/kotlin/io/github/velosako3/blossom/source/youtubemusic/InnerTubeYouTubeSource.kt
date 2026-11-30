// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.youtubemusic

import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.api.MusicSource
import io.github.velosako3.blossom.source.api.SearchFilter
import io.github.velosako3.blossom.source.api.SearchResults
import io.github.velosako3.blossom.source.api.StreamInfo
import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.header
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import kotlinx.io.IOException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

/**
 * Plain YouTube uploads (not YouTube Music), where re-uploads of leaks end up; used by "Find replacement". Search is
 * YouTube's own web search (videos only); playback goes through [streams]. The iOS counterpart of [YouTubeSource]
 * (which needs NewPipe, JVM only).
 */
class InnerTubeYouTubeSource(
    private val streams: YtmStreams,
    private val http: HttpClient = blossomHttpClient(),
) : MusicSource {
    override val kind = SourceKind.YOUTUBE
    private val json = Json { ignoreUnknownKeys = true }

    override suspend fun search(query: String, filter: SearchFilter): SearchResults {
        val body = buildJsonObject {
            putJsonObject("context") { putJsonObject("client") { put("clientName", "WEB"); put("clientVersion", WEB_VERSION); put("hl", "en"); put("gl", "US") } }
            put("query", query)
            put("params", VIDEOS_ONLY)
        }
        val r = http.post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false") {
            contentType(ContentType.Application.Json)
            header("X-Youtube-Client-Name", "1")
            header("X-Youtube-Client-Version", WEB_VERSION)
            setBody(body.toString())
        }
        if (!r.status.isSuccess()) throw IOException("YouTube search HTTP ${r.status.value}")
        return SearchResults(parse(json.parseToJsonElement(r.bodyAsText())))
    }

    override suspend fun track(id: TrackId): Track? = null

    override suspend fun resolveStream(id: TrackId, quality: AudioQuality): StreamInfo = streams.resolve(id.sourceId, quality)

    companion object {
        private const val WEB_VERSION = "2.20251120.01.00"
        /** The "Videos" filter chip. */
        private const val VIDEOS_ONLY = "EgIQAQ%3D%3D"

        /** Every `videoRenderer` in a search answer, in order (wherever YouTube nests them this month). */
        fun parse(root: JsonElement): List<Track> {
            val out = mutableListOf<Track>()
            fun walk(e: JsonElement) {
                when (e) {
                    is JsonObject -> {
                        (e["videoRenderer"] as? JsonObject)?.let { v -> video(v)?.let(out::add) }
                        e.values.forEach(::walk)
                    }
                    is JsonArray -> e.forEach(::walk)
                    else -> Unit
                }
            }
            walk(root)
            return out.distinctBy { it.id }
        }

        private fun JsonElement?.text(): String? = (this as? JsonObject)?.let { o ->
            (o["simpleText"] as? JsonPrimitive)?.contentOrNull
                ?: (o["runs"] as? JsonArray)?.joinToString("") { ((it as? JsonObject)?.get("text") as? JsonPrimitive)?.contentOrNull.orEmpty() }
        }

        private fun video(v: JsonObject): Track? {
            val id = (v["videoId"] as? JsonPrimitive)?.contentOrNull ?: return null
            val length = v["lengthText"].text()?.split(':')?.mapNotNull { it.trim().toLongOrNull() }
            val seconds = length?.fold(0L) { acc, n -> acc * 60 + n } ?: 0
            val thumbs = ((v["thumbnail"] as? JsonObject)?.get("thumbnails") as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
            return Track(
                id = TrackId.of(SourceKind.YOUTUBE, id),
                title = v["title"].text() ?: return null,
                artists = listOf(ArtistRef(null, (v["ownerText"] ?: v["longBylineText"]).text() ?: YtmParser.UNKNOWN)),
                album = null,
                durationMs = seconds * 1000,
                artworkUrl = thumbs.maxByOrNull { ((it["width"] as? JsonPrimitive)?.contentOrNull?.toIntOrNull()) ?: 0 }?.let { (it["url"] as? JsonPrimitive)?.contentOrNull }?.substringBefore('?'),
            )
        }
    }
}
