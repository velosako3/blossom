// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.backends

import kotlinx.coroutines.IO
import com.fleeksoft.ksoup.Ksoup
import com.fleeksoft.ksoup.parser.Parser
import io.github.velosako3.blossom.feature.sync.RemoteFileMissing
import io.github.velosako3.blossom.feature.sync.lan.SharedMap
import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.HttpRequestBuilder
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.request.url
import io.ktor.client.statement.readRawBytes
import io.ktor.content.ByteArrayContent
import io.ktor.http.ContentType
import io.ktor.http.HttpMethod
import io.ktor.http.URLBuilder
import io.ktor.http.Url
import io.ktor.http.appendPathSegments
import io.ktor.http.decodeURLPart
import kotlinx.io.IOException
import kotlin.io.encoding.Base64
import io.github.velosako3.blossom.feature.sync.RemoteFile
import io.github.velosako3.blossom.feature.sync.SyncBackend
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.time.Instant

/**
 * A WebDAV folder (Nextcloud, ownCloud, a NAS) with basic auth; the password is read from the secure store each time.
 * Listing walks collections with `PROPFIND Depth: 1` (many servers refuse `infinity`); writes create missing parents
 * with `MKCOL` first.
 */
class WebDavBackend(
    baseUrl: String,
    private val username: String,
    private val http: HttpClient = blossomHttpClient(timeoutMs = 60_000),
    private val password: suspend () -> String?,
) : SyncBackend {
    private val base: Url = Url(baseUrl.let { if (it.endsWith("/")) it else "$it/" })
    override val id = "webdav:$base"
    private val knownCollections = SharedMap<String, Unit>()

    private suspend fun auth() = "Basic " + Base64.Default.encode("$username:${password() ?: throw SignInRequired()}".encodeToByteArray())

    /** [path] under the base folder, each segment encoded; [collection] adds the trailing slash. */
    private fun target(path: String, collection: Boolean = false): String = URLBuilder(base).apply {
        val parts = path.trim('/').split('/').filter { it.isNotEmpty() }
        if (parts.isNotEmpty() || collection) appendPathSegments(parts + if (collection) listOf("") else emptyList())
    }.buildString()

    private class Response(val code: Int, val body: ByteArray) { val isSuccessful get() = code in 200..299 }

    private suspend fun call(block: HttpRequestBuilder.() -> Unit): Response {
        val auth = auth()
        val r = http.request { block(); header("Authorization", auth) }
        if (r.status.value == 401) throw SignInRequired()
        return Response(r.status.value, r.readRawBytes())
    }

    override suspend fun list(prefix: String): List<RemoteFile> = withContext(Dispatchers.IO) {
        val dir = prefix.trim('/').substringBeforeLast('/', "").let { if (prefix.endsWith("/") || '.' !in prefix.substringAfterLast('/')) prefix.trim('/') else it }
        val out = mutableListOf<RemoteFile>()
        val queue = ArrayDeque(listOf(dir))
        while (queue.isNotEmpty()) {
            val d = queue.removeFirst()
            val collection = if (d.isEmpty()) base.toString() else target(d, collection = true)
            val r = call {
                url(collection); method = PROPFIND
                header("Depth", "1")
                setBody(ByteArrayContent(PROPS.encodeToByteArray(), ContentType.parse("application/xml; charset=utf-8")))
            }
            if (r.code == 404) continue
            if (r.code != 207) throw IOException("PROPFIND HTTP ${r.code}")
            for (entry in parse(r.body.decodeToString())) {
                val rel = relative(entry.href) ?: continue
                if (rel.trimEnd('/') == d) continue
                if (entry.collection) queue += rel.trimEnd('/')
                else if (rel.startsWith(prefix.trimStart('/'))) out += RemoteFile(rel, entry.size, entry.modified, entry.etag)
            }
        }
        out
    }

    override suspend fun read(path: String): ByteArray = withContext(Dispatchers.IO) {
        val r = call { url(target(path)) }
        if (r.code == 404) throw RemoteFileMissing(path)
        if (!r.isSuccessful) throw IOException("GET HTTP ${r.code}")
        r.body
    }

    override suspend fun write(path: String, bytes: ByteArray) = withContext(Dispatchers.IO) {
        // Parents first: MKCOL each missing collection (405 = it already exists).
        val parts = path.trim('/').split('/').dropLast(1)
        for (i in parts.indices) {
            val dir = parts.take(i + 1).joinToString("/")
            if (knownCollections[dir] != null) continue
            val r = call { url(target(dir, collection = true)); method = MKCOL }
            if (r.code != 201 && r.code != 405 && r.code != 301) throw IOException("MKCOL $dir HTTP ${r.code}")
            knownCollections[dir] = Unit
        }
        val r = call { url(target(path)); method = HttpMethod.Put; setBody(ByteArrayContent(bytes, ContentType.Application.OctetStream)) }
        if (!r.isSuccessful) throw IOException("PUT HTTP ${r.code}")
        Unit
    }

    /** A server href (absolute path or URL) as a path relative to the base folder; null when outside it. */
    private fun relative(href: String): String? {
        val path = (if (href.startsWith("http")) Url(href).encodedPath else href).decodeURLPart()
        val root = base.encodedPath.decodeURLPart()
        return if (path.startsWith(root)) path.removePrefix(root) else null
    }

    private class Entry(val href: String, val collection: Boolean, val size: Long, val etag: String?, val modified: Instant?)

    /** A multistatus answer: DAV: elements by local name, whatever prefix the server gave them (d:, D:, none). */
    private fun parse(xml: String): List<Entry> {
        val doc = Ksoup.parse(html = xml, parser = Parser.xmlParser())
        fun local(name: String) = name.substringAfter(':').lowercase()
        return doc.getAllElements().filter { local(it.tagName()) == "response" }.map { r ->
            fun first(name: String) = r.getAllElements().firstOrNull { local(it.tagName()) == name }
            Entry(
                href = first("href")?.wholeText()?.trim().orEmpty(),
                collection = first("collection") != null,
                size = first("getcontentlength")?.wholeText()?.trim()?.toLongOrNull() ?: 0,
                etag = first("getetag")?.wholeText()?.trim(),
                modified = null,
            )
        }
    }

    private companion object {
        val PROPFIND = HttpMethod("PROPFIND")
        val MKCOL = HttpMethod("MKCOL")
        const val PROPS = """<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getetag/><d:getlastmodified/></d:prop></d:propfind>"""
    }
}
