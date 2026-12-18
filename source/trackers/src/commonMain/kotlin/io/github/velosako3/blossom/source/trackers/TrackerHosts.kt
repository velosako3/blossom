// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.source.api.StreamInfo
import io.github.velosako3.blossom.source.api.TrackUnavailableException
import io.ktor.client.HttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.statement.bodyAsText
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * Turns a tracker's file-host link into a stream. Every host here serves the file itself with byte ranges:
 * - pillows.su `/f/<hash>` → `api.pillows.su/api/download/<hash>`
 * - imgur.gg `/f/<id>` → the `cdnUrl` from `imgur.gg/api/file/<id>`
 * - pixeldrain `/u/<id>` → `/api/file/<id>`, `/d/<id>` → `/api/filesystem/<id>`
 * - music.froste.lol `/song/<id>/…` → `/song/<id>/download`
 * - archive.org `/download/…`, juicewrldapi.com and plain audio file links → as they are
 */
class TrackerHosts(private val http: HttpClient) {
    suspend fun resolve(link: String): StreamInfo {
        val url = normalizeLink(link) ?: throw TrackUnavailableException("not a link: $link")
        val host = hostOf(url)
        return when {
            host == "pillows.su" -> {
                val hash = PILLOWS.find(url)?.groupValues?.get(1) ?: throw TrackUnavailableException("pillows.su link without a file")
                stream("https://api.pillows.su/api/download/$hash", "audio/mpeg")
            }
            host == "imgur.gg" -> {
                val id = IMGUR_GG.find(url)?.groupValues?.get(1) ?: throw TrackUnavailableException("imgur.gg link without a file")
                val response = http.get("https://imgur.gg/api/file/$id")
                gone(response.status)
                val o = Json.parseToJsonElement(response.bodyAsText()).jsonObject
                val cdn = o["cdnUrl"]?.jsonPrimitive?.content ?: throw TrackUnavailableException("imgur.gg file has no download")
                stream(cdn, o["type"]?.jsonPrimitive?.content ?: mimeFor(cdn))
            }
            host == "pixeldrain.com" -> {
                val m = PIXELDRAIN.find(url) ?: throw TrackUnavailableException("pixeldrain list, not a file")
                val api = if (m.groupValues[1] == "d") "filesystem" else "file"
                stream("https://pixeldrain.com/api/$api/${m.groupValues[2]}", mimeFor(url))
            }
            host == "music.froste.lol" -> {
                val id = FROSTE.find(url)?.groupValues?.get(1) ?: throw TrackUnavailableException("froste link without a song")
                stream("https://music.froste.lol/song/$id/download", "audio/mpeg")
            }
            else -> stream(url, mimeFor(url))
        }
    }

    private fun stream(url: String, mime: String) = StreamInfo(url, mapOf(HttpHeaders.UserAgent to USER_AGENT), mime, null, null)

    private fun gone(status: HttpStatusCode) {
        if (status == HttpStatusCode.NotFound || status == HttpStatusCode.Gone) throw TrackUnavailableException("the file was removed")
        if (status.value >= 400) throw IllegalStateException("host answered ${status.value}") // maybe temporary: the player retries
    }

    companion object {
        const val USER_AGENT = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0"
        private val PILLOWS = Regex("""/f/([0-9a-fA-F]{16,64})""")
        private val IMGUR_GG = Regex("""/f/([A-Za-z0-9_-]+)""")
        private val PIXELDRAIN = Regex("""/([ud])/([A-Za-z0-9]+)""")
        private val FROSTE = Regex("""/song/([0-9a-fA-F]{16,64})""")
        private val AUDIO_FILE = Regex("""(?i)\.(mp3|m4a|aac|flac|wav|ogg|opus)(?:[?#].*)?$""")

        /** Links blossom can stream through [resolve]. */
        fun canStream(url: String, host: String = hostOf(url)): Boolean = when {
            host == "pillows.su" -> PILLOWS.containsMatchIn(url)
            host == "imgur.gg" -> IMGUR_GG.containsMatchIn(url)
            host == "pixeldrain.com" -> PIXELDRAIN.containsMatchIn(url)
            host == "music.froste.lol" -> FROSTE.containsMatchIn(url)
            host == "juicewrldapi.com" -> true
            host == "archive.org" -> "/download/" in url && AUDIO_FILE.containsMatchIn(url)
            else -> AUDIO_FILE.containsMatchIn(url.substringAfter("://").substringAfter('/', ""))
        }

        internal fun mimeFor(url: String): String = when (AUDIO_FILE.find(url)?.groupValues?.get(1)?.lowercase()) {
            "m4a", "aac" -> "audio/mp4"
            "flac" -> "audio/flac"
            "wav" -> "audio/wav"
            "ogg" -> "audio/ogg"
            "opus" -> "audio/ogg; codecs=opus"
            else -> "audio/mpeg"
        }
    }
}
