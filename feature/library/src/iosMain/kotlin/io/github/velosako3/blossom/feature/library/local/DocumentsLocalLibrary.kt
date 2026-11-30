// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.feature.library.local

import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import platform.AVFoundation.AVMetadataCommonKeyAlbumName
import platform.AVFoundation.AVMetadataCommonKeyArtist
import platform.AVFoundation.AVMetadataCommonKeyArtwork
import platform.AVFoundation.AVMetadataCommonKeyTitle
import platform.AVFoundation.AVMetadataItem
import platform.AVFoundation.commonKey
import platform.AVFoundation.dataValue
import platform.AVFoundation.stringValue
import platform.AVFoundation.AVURLAsset
import platform.AVFoundation.commonMetadata
import platform.AVFoundation.duration
import platform.CoreMedia.CMTimeGetSeconds
import platform.Foundation.NSData
import platform.Foundation.NSFileManager
import platform.Foundation.NSFileModificationDate
import platform.Foundation.NSFileSize
import platform.Foundation.NSNumber
import platform.Foundation.NSDate
import platform.Foundation.NSURL
import platform.Foundation.timeIntervalSince1970
import platform.Foundation.writeToFile
import platform.posix.memcpy

/**
 * Songs in the app's Documents folder: files added through blossom's file picker (copied in) or dropped into
 * "On My iPhone › blossom" in the Files app / Finder. Tags and artwork come from AVFoundation; unchanged files aren't
 * re-read. ogg/opus aren't listed: AVFoundation can't play them.
 */
class DocumentsLocalLibrary(
    val folder: String,
    private val artworkDir: String,
    private val scope: CoroutineScope,
) : LocalLibrary {
    private val files = MutableStateFlow<List<ScannedFile>?>(null)
    private val cache = HashMap<String, ScannedFile>()
    private val lock = Mutex()
    private val fm = NSFileManager.defaultManager

    init { scope.launch(Dispatchers.IO) { rescan() } }

    override fun tracks(): Flow<List<Track>> = files.filterNotNull().map { list -> list.map { it.track }.sortedBy { it.title.lowercase() } }

    override suspend fun rescan() = lock.withLock {
        withContext(Dispatchers.IO) {
            fm.createDirectoryAtPath(folder, true, null, null)
            val paths = (fm.subpathsOfDirectoryAtPath(folder, null).orEmpty()).map { "$folder/$it" }
                .filter { it.substringAfterLast('.', "").lowercase() in PLAYABLE }
            files.value = paths.mapNotNull { scan(it) }
            cache.keys.retainAll(paths.toSet())
            Unit
        }
    }

    override fun pathFor(id: TrackId): String? = files.value?.firstOrNull { it.track.id == id }?.path?.takeIf { fm.fileExistsAtPath(it) }

    private fun scan(path: String): ScannedFile? {
        val attrs = fm.attributesOfItemAtPath(path, null) ?: return null
        val size = (attrs[NSFileSize] as? NSNumber)?.longLongValue ?: 0
        val mtime = ((attrs[NSFileModificationDate] as? NSDate)?.timeIntervalSince1970 ?: 0.0).times(1000).toLong()
        cache[path]?.takeIf { it.mtime == mtime && it.size == size }?.let { return it }
        val name = path.substringAfterLast('/')
        val track = runCatching {
            val asset = AVURLAsset(uRL = NSURL.fileURLWithPath(path), options = null)
            val meta = asset.commonMetadata.filterIsInstance<AVMetadataItem>()
            fun text(key: String?) = meta.firstOrNull { it.commonKey == key }?.stringValue
            val seconds = CMTimeGetSeconds(asset.duration).takeIf { !it.isNaN() && it > 0 } ?: 0.0
            val base = localTrack(text(AVMetadataCommonKeyTitle), text(AVMetadataCommonKeyArtist), text(AVMetadataCommonKeyAlbumName), (seconds * 1000).toLong(), name, null)
            val art = meta.firstOrNull { it.commonKey == AVMetadataCommonKeyArtwork }?.dataValue?.let { cacheArtwork(base.id.sourceId, it) }
            base.copy(artworkUrl = art)
        }.getOrElse { localTrack(null, null, null, 0, name, null) }
        return ScannedFile(track, path, mtime, size).also { cache[path] = it }
    }

    private fun cacheArtwork(key: String, data: NSData): String? {
        fm.createDirectoryAtPath(artworkDir, true, null, null)
        val bytes = ByteArray(data.length.toInt()).also { b -> if (b.isNotEmpty()) b.usePinned { memcpy(it.addressOf(0), data.bytes, data.length) } }
        val out = "$artworkDir/${key.filter { it.isLetterOrDigit() }.take(40)}-${bytes.contentHashCode().toUInt().toString(16)}.img"
        if (!fm.fileExistsAtPath(out) && !data.writeToFile(out, true)) return null
        return NSURL.fileURLWithPath(out).absoluteString
    }

    private companion object {
        val PLAYABLE = setOf("mp3", "m4a", "aac", "wav", "flac", "aiff", "alac", "caf")
    }
}
