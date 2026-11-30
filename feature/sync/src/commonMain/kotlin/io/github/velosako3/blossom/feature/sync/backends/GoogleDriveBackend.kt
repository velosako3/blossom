// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.backends

import io.github.velosako3.blossom.feature.sync.RemoteFileMissing
import io.ktor.client.request.header
import io.ktor.client.request.setBody
import io.ktor.client.request.url
import io.ktor.content.ByteArrayContent
import io.ktor.http.ContentType
import io.ktor.http.HttpMethod
import io.ktor.http.URLBuilder
import kotlinx.io.IOException
import io.github.velosako3.blossom.feature.sync.RemoteFile
import io.github.velosako3.blossom.feature.sync.SyncBackend
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Google Drive's hidden app-data folder (`drive.appdata`: blossom sees only its own files, they don't appear in the
 * user's Drive). Drive has no folders there, so each file is named by its full sync path.
 */
class GoogleDriveBackend(
    private val oauth: OAuthClient,
    private val apiBase: String = "https://www.googleapis.com",
) : SyncBackend {
    override val id = "gdrive"
    private val json = Json { ignoreUnknownKeys = true }
    /** Path → Drive file ID, from the last listing. */
    private val ids = io.github.velosako3.blossom.feature.sync.lan.SharedMap<String, String>()

    override suspend fun list(prefix: String): List<RemoteFile> {
        val out = mutableListOf<RemoteFile>()
        var page: String? = null
        do {
            val url = URLBuilder("$apiBase/drive/v3/files").apply {
                parameters.append("spaces", "appDataFolder")
                parameters.append("q", "trashed = false")
                parameters.append("pageSize", "1000")
                parameters.append("fields", "nextPageToken,files(id,name,size,md5Checksum,modifiedTime)")
                page?.let { parameters.append("pageToken", it) }
            }.buildString()
            val o = oauth.authorized { url(url); header("Authorization", "Bearer $it") }.let { r ->
                if (!r.isSuccessful) throw IOException("Drive list HTTP ${r.code}")
                json.parseToJsonElement(r.text()) as JsonObject
            }
            for (f in (o["files"] as? JsonArray).orEmpty()) {
                f as JsonObject
                val name = (f["name"] as? JsonPrimitive)?.content ?: continue
                val fileId = (f["id"] as? JsonPrimitive)?.content ?: continue
                ids[name] = fileId
                if (name.startsWith(prefix)) out += RemoteFile(name, (f["size"] as? JsonPrimitive)?.content?.toLongOrNull() ?: 0, null, (f["md5Checksum"] as? JsonPrimitive)?.content)
            }
            page = (o["nextPageToken"] as? JsonPrimitive)?.content
        } while (page != null)
        return out
    }

    private suspend fun idOf(path: String): String? = ids[path] ?: run { list(path); ids[path] }

    override suspend fun read(path: String): ByteArray {
        val fileId = idOf(path) ?: throw RemoteFileMissing(path)
        val url = URLBuilder("$apiBase/drive/v3/files/$fileId").apply { parameters.append("alt", "media") }.buildString()
        return oauth.authorized { url(url); header("Authorization", "Bearer $it") }.let { r ->
            if (r.code == 404) { ids.remove(path); throw RemoteFileMissing(path) }
            if (!r.isSuccessful) throw IOException("Drive download HTTP ${r.code}")
            r.body
        }
    }

    override suspend fun write(path: String, bytes: ByteArray) {
        val existing = idOf(path)
        val request: io.ktor.client.request.HttpRequestBuilder.(String) -> Unit = if (existing != null) { bearer ->
            url(URLBuilder("$apiBase/upload/drive/v3/files/$existing").apply { parameters.append("uploadType", "media") }.buildString())
            method = HttpMethod.Patch
            header("Authorization", "Bearer $bearer")
            setBody(ByteArrayContent(bytes, ContentType.Application.OctetStream))
        } else { bearer ->
            val meta = buildJsonObject { put("name", path); put("parents", buildJsonArray { add(JsonPrimitive("appDataFolder")) }) }.toString()
            // multipart/related (metadata, then the bytes), as Drive's upload API asks; built by hand.
            val boundary = "blossom" + io.github.velosako3.blossom.core.platform.secureRandomBytes(12).joinToString("") { (it.toInt() and 0xff).toString(16).padStart(2, '0') }
            val body = ("--$boundary\r\nContent-Type: application/json; charset=utf-8\r\n\r\n$meta\r\n" +
                "--$boundary\r\nContent-Type: application/octet-stream\r\n\r\n").encodeToByteArray() + bytes + "\r\n--$boundary--\r\n".encodeToByteArray()
            url(URLBuilder("$apiBase/upload/drive/v3/files").apply { parameters.append("uploadType", "multipart"); parameters.append("fields", "id") }.buildString())
            method = HttpMethod.Post
            header("Authorization", "Bearer $bearer")
            setBody(ByteArrayContent(body, ContentType.parse("multipart/related; boundary=$boundary")))
        }
        oauth.authorized(request).let { r ->
            if (!r.isSuccessful) throw IOException("Drive upload HTTP ${r.code}")
            ((json.parseToJsonElement(r.text()) as? JsonObject)?.get("id") as? JsonPrimitive)?.content?.let { ids[path] = it }
        }
    }
}
