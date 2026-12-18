// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync

import kotlin.time.Instant

data class RemoteFile(val path: String, val sizeBytes: Long, val modifiedAt: Instant?, val etag: String?)

/** A shared place every device reads and writes sync files in: a folder, WebDAV, Google Drive, Dropbox. */
interface SyncBackend {
    val id: String
    /** Files whose path starts with [prefix] (recursively). */
    suspend fun list(prefix: String): List<RemoteFile>
    suspend fun read(path: String): ByteArray
    suspend fun write(path: String, bytes: ByteArray)
}

/**
 * Settings that follow you between devices (their preference keys). Never secrets, never device-specific values:
 * glass quality, the equalizer, folders, offline limits, window size.
 */
object SyncedSettings {
    val keys: Set<String> = setOf("ui.theme", "ui.reduceMotion", "player.crossfade", "player.autoplay", "untitledAutoSaveOffline", "library.organize")
}

/** The file isn't on the backend (any platform; on the JVM it's an IOException like FileNotFoundException). */
class RemoteFileMissing(path: String) : kotlinx.io.IOException("not found: $path")
