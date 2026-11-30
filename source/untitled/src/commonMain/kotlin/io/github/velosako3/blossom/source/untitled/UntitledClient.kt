// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.untitled

import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.statement.bodyAsText
import io.ktor.http.URLBuilder
import io.ktor.http.appendPathSegments
import kotlinx.io.IOException
import kotlinx.coroutines.IO
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * untitled.stream's public page data and storage signing, as its web player uses them. No account: links are public;
 * a private or removed link answers 204 (page data) and is reported as [Gone]. Cloudflare in front of the site
 * challenges unknown user agents, so every request carries a desktop browser's.
 */
class UntitledClient(
    private val base: String = "https://untitled.stream",
    private val http: HttpClient = blossomHttpClient(),
) {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true }

    class Gone(what: String) : IOException("untitled link is private or was removed: $what")

    private val projects = kotlin.concurrent.atomics.AtomicReference(emptyMap<String, Pair<Long, JsonObject>>())
    private fun now() = kotlin.time.Clock.System.now().toEpochMilliseconds()

    /** A project's page data, remembered for 10 minutes (each of its tracks would otherwise fetch it again). */
    suspend fun project(slug: String): JsonObject {
        projects.load()[slug]?.let { (at, data) -> if (now() - at < 600_000) return data }
        val data = page("/library/project/$slug", "routes/library.project.\$projectSlug").obj("project") ?: throw Gone(slug)
        while (true) { val old = projects.load(); if (projects.compareAndSet(old, old + (slug to (now() to data)))) break }
        return data
    }

    suspend fun track(slug: String): JsonObject =
        page("/library/track/$slug", "routes/library.track.\$trackSlug").obj("track") ?: throw Gone(slug)

    /** A short-lived signed URL for a storage object (`https://…/storage/v1/object/<bucket>/<path>`), and its lifetime. */
    suspend fun signedUrl(storageUrl: String): Pair<String, Long> {
        val rest = storageUrl.substringAfter("/storage/v1/object/", "").substringBefore('?')
        val bucket = rest.substringBefore('/')
        val path = rest.substringAfter('/', "")
        if (bucket.isEmpty() || path.isEmpty()) throw IOException("not a storage URL")
        // The path goes in as ONE encoded segment (slashes as %2F), as untitled's own player sends it.
        val url = URLBuilder("$base/api/storage/buckets").apply {
            appendPathSegments(bucket, "objects", path, "signedUrl", encodeSlash = true)
            parameters.append("durationInSeconds", "3600")
            parameters.append("cacheBufferInSeconds", "300")
        }.buildString()
        val body = get(url, json = true) ?: throw Gone(path)
        val o = json.parseToJsonElement(body) as JsonObject
        val signed = o.str("url") ?: throw IOException("no signed url")
        return signed to (o.long("expiresInMs") ?: 3_600_000)
    }

    /** Where an invite link leads (redirects are followed). */
    suspend fun followInvite(code: String): String = withContext(Dispatchers.IO) {
        http.get("$base/invite/$code") { header("User-Agent", USER_AGENT) }.call.request.url.toString()
    }

    private suspend fun page(path: String, route: String): JsonObject {
        val url = URLBuilder("$base$path").apply { parameters.append("_data", route) }.buildString()
        val body = get(url, json = false)?.takeIf { it.isNotBlank() } ?: throw Gone(path)
        return json.parseToJsonElement(body) as JsonObject
    }

    /** Null for "private or removed": 204, 404, or a redirect to the login page. */
    private suspend fun get(url: String, json: Boolean): String? = withContext(Dispatchers.IO) {
        val r = http.get(url) { header("User-Agent", USER_AGENT); if (json) header("Content-Type", "application/json") }
        val code = r.status.value
        when {
            // 401/403 here is a private or revoked link (the page data needs no account): gone, not an outage.
            code == 204 || code == 401 || code == 403 || code == 404 || r.call.request.url.encodedPath.startsWith("/login") -> null
            code !in 200..299 -> throw IOException("untitled HTTP $code")
            else -> r.bodyAsText()
        }
    }

    companion object {
        const val USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36"
    }
}

internal fun JsonElement.obj(key: String) = (this as? JsonObject)?.get(key) as? JsonObject
internal fun JsonElement.str(key: String) = ((this as? JsonObject)?.get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content
internal fun JsonElement.long(key: String) = ((this as? JsonObject)?.get(key) as? JsonPrimitive)?.longOrNull
internal fun JsonElement.double(key: String) = ((this as? JsonObject)?.get(key) as? JsonPrimitive)?.content?.toDoubleOrNull()
