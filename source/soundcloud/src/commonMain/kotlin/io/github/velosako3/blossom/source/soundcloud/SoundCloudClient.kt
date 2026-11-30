// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.soundcloud

import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.statement.bodyAsText
import io.ktor.http.URLBuilder
import io.ktor.http.Url
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.io.IOException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement


/**
 * SoundCloud's public web API (api-v2), as the website uses it: no account. The website's public `client_id` is read
 * from its script bundles and read again when the API stops accepting it.
 */
class SoundCloudClient(
    private val webBase: String = "https://soundcloud.com",
    private val apiBase: String = "https://api-v2.soundcloud.com",
    /** Where `on.soundcloud.com` short links live (tests point it at a fake). */
    private val shortBase: String = "https://on.soundcloud.com",
    private val http: HttpClient = blossomHttpClient(),
) {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true }
    private val lock = Mutex()
    @kotlin.concurrent.Volatile private var clientId: String? = null
    private val noRedirects by lazy { http.config { followRedirects = false } }

    /** The id to use. [rejected] is the one the API just refused, so concurrent callers refresh once, not each. */
    private suspend fun clientId(rejected: String?): String = lock.withLock {
        clientId?.let { if (it != rejected) return it }
        val home = text("$webBase/")
        val scripts = SCRIPT.findAll(home).map { it.groupValues[1] }.toList()
        // The id sits in one of the last bundles.
        val id = scripts.asReversed().firstNotNullOfOrNull { src -> CLIENT_ID.find(text(src))?.groupValues?.get(1) }
            ?: throw IOException("SoundCloud client id not found")
        clientId = id
        id
    }

    /** GET [path] on the API with the client id; retried once with a fresh id on 401/403. */
    suspend fun api(path: String, params: Map<String, String> = emptyMap()): JsonElement = withContext(Dispatchers.IO) {
        var rejected: String? = null
        while (true) {
            val id = clientId(rejected)
            val url = URLBuilder("$apiBase$path").apply {
                params.forEach { (k, v) -> parameters.append(k, v) }
                parameters.append("client_id", id)
            }.build()
            val (code, body) = get(url.toString())
            if ((code == 401 || code == 403) && rejected == null) { rejected = id; continue }
            if (code == 404) throw NotFound(url.encodedPath)
            if (code !in 200..299) throw IOException("SoundCloud HTTP $code")
            return@withContext json.parseToJsonElement(body)
        }
        @Suppress("UNREACHABLE_CODE") error("unreachable")
    }

    /** A transcoding URL as returned by the API (absolute), with the client id and the track's authorization. */
    suspend fun streamUrl(transcodingUrl: String, trackAuthorization: String?): String = withContext(Dispatchers.IO) {
        var rejected: String? = null
        while (true) {
            val id = clientId(rejected)
            val url = URLBuilder(transcodingUrl).apply {
                parameters.append("client_id", id)
                trackAuthorization?.let { parameters.append("track_authorization", it) }
            }.buildString()
            val (code, body) = get(url)
            if ((code == 401 || code == 403) && rejected == null) { rejected = id; continue }
            if (code !in 200..299) throw IOException("SoundCloud stream HTTP $code")
            return@withContext json.parseToJsonElement(body).str("url") ?: throw IOException("no stream url")
        }
        @Suppress("UNREACHABLE_CODE") error("unreachable")
    }

    /** Where an `on.soundcloud.com` short link points (one redirect, not followed further). */
    suspend fun followShortLink(code: String): String = withContext(Dispatchers.IO) {
        val r = noRedirects.get("$shortBase/$code") { header("User-Agent", USER_AGENT) }
        r.headers["Location"] ?: throw IOException("short link did not redirect (${r.status.value})")
    }

    private suspend fun text(url: String): String = withContext(Dispatchers.IO) {
        val (code, body) = get(url)
        if (code !in 200..299) throw IOException("SoundCloud HTTP $code for $url")
        body
    }

    private suspend fun get(url: String): Pair<Int, String> =
        http.get(url) { header("User-Agent", USER_AGENT) }.let { it.status.value to it.bodyAsText() }

    class NotFound(path: String) : IOException("not found: $path")

    private companion object {
        val SCRIPT = Regex("""<script crossorigin src="([^"]+\.js)"""")
        val CLIENT_ID = Regex("""client_id\s*:\s*"([A-Za-z0-9]{32})"""")
        const val USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"
    }
}
