// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player

import io.github.velosako3.blossom.core.model.Track
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.useContents
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import platform.Foundation.create
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import platform.AVFAudio.AVAudioSession
import platform.AVFAudio.AVAudioSessionCategoryPlayback
import platform.AVFAudio.setActive
import platform.AVFoundation.AVPlayer
import platform.AVFoundation.AVPlayerItem
import platform.AVFoundation.AVPlayerItemDidPlayToEndTimeNotification
import platform.AVFoundation.AVPlayerItemFailedToPlayToEndTimeNotification
import platform.AVFoundation.AVPlayerItemStatusFailed
import platform.AVFoundation.AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate
import platform.AVFoundation.AVURLAsset
import platform.AVFoundation.addPeriodicTimeObserverForInterval
import platform.AVFoundation.currentItem
import platform.AVFoundation.currentTime
import platform.AVFoundation.duration
import platform.AVFoundation.pause
import platform.AVFoundation.play
import platform.AVFoundation.rate
import platform.AVFoundation.reasonForWaitingToPlay
import platform.AVFoundation.error
import platform.AVFoundation.removeTimeObserver
import platform.AVFoundation.replaceCurrentItemWithPlayerItem
import platform.AVFoundation.resourceLoader
import platform.AVFoundation.seekToTime
import platform.AVFoundation.timeControlStatus
import platform.AVFoundation.volume
import platform.CoreMedia.CMTimeGetSeconds
import platform.CoreMedia.CMTimeMake
import platform.CoreMedia.CMTimeMakeWithSeconds
import platform.Foundation.NSNotificationCenter
import platform.Foundation.NSOperationQueue
import platform.Foundation.NSURL
import platform.MediaPlayer.MPMediaItemPropertyArtist
import platform.MediaPlayer.MPMediaItemPropertyPlaybackDuration
import platform.MediaPlayer.MPMediaItemPropertyTitle
import platform.MediaPlayer.MPNowPlayingInfoCenter
import platform.MediaPlayer.MPNowPlayingInfoPropertyElapsedPlaybackTime
import platform.MediaPlayer.MPRemoteCommandCenter
import platform.MediaPlayer.MPRemoteCommandHandlerStatusSuccess
import platform.darwin.NSObjectProtocol

/**
 * iOS playback through AVPlayer: remote streams with their request headers, background audio (the Playback session
 * category), and the lock screen / Control Center through MPNowPlayingInfoCenter. [remote] receives the lock screen's
 * commands ("play", "pause", "next", "previous") so the player's own state stays the truth.
 *
 * Saved songs play through [OfflineLoader], which decrypts the requested byte ranges on the fly (no plaintext on
 * disk); local files play straight from their path.
 */
@OptIn(ExperimentalForeignApi::class)
class AvPlayerEngine(
    /** Opens a saved song's encrypted file (null: not saved or unreadable). */
    private val offlineReader: (io.github.velosako3.blossom.core.model.TrackId) -> io.github.velosako3.blossom.core.offline.DecryptingReader? = { null },
) : PlaybackEngine {
    private val player = AVPlayer()
    private val _events = MutableSharedFlow<EngineEvent>(extraBufferCapacity = 64)
    override val events: Flow<EngineEvent> = _events
    override var mediaId: Long = 0
        private set
    private var timeObserver: Any? = null
    private val observers = mutableListOf<NSObjectProtocol>()
    private var track: Track? = null
    private var wasWaiting = false
    private var loader: OfflineLoader? = null
    private val equalizer = AvEqualizer()

    /** Every new song: the equalizer's tap, once the equalizer has been on (see [AvEqualizer]). */
    private fun replace(item: AVPlayerItem) {
        if (equalizer.everEnabled) equalizer.attach(item)
        player.replaceCurrentItemWithPlayerItem(item)
    }

    override fun setEqualizer(settings: io.github.velosako3.blossom.core.player.eq.EqSettings) {
        val first = settings.enabled && !equalizer.everEnabled
        equalizer.set(settings)
        if (first) player.currentItem?.let { equalizer.attach(it) } // turned on mid-song
    }

    init {
        runCatching {
            AVAudioSession.sharedInstance().setCategory(AVAudioSessionCategoryPlayback, null)
            AVAudioSession.sharedInstance().setActive(true, null)
        }
        timeObserver = player.addPeriodicTimeObserverForInterval(CMTimeMake(1, 4), null) { time ->
            val id = mediaId
            val position = (CMTimeGetSeconds(time) * 1000).toLong().coerceAtLeast(0)
            val item = player.currentItem
            val duration = item?.duration?.let { d -> CMTimeGetSeconds(d).takeIf { !it.isNaN() && it > 0 } }?.let { (it * 1000).toLong() } ?: 0
            _events.tryEmit(EngineEvent.Position(position, duration, id))
            if (item?.status == AVPlayerItemStatusFailed) _events.tryEmit(EngineEvent.Error(null, Exception(item.error?.localizedDescription ?: "AVPlayer failed"), id))
            val waiting = player.timeControlStatus == AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate
            if (waiting != wasWaiting) { wasWaiting = waiting; _events.tryEmit(EngineEvent.Buffering(waiting, id)) }
            updateNowPlaying(position, duration)
        }
        val center = NSNotificationCenter.defaultCenter
        observers += center.addObserverForName(AVPlayerItemDidPlayToEndTimeNotification, null, NSOperationQueue.mainQueue) { note ->
            if (note?.`object` == player.currentItem) _events.tryEmit(EngineEvent.Ended(mediaId))
        }
        observers += center.addObserverForName(AVPlayerItemFailedToPlayToEndTimeNotification, null, NSOperationQueue.mainQueue) { note ->
            if (note?.`object` == player.currentItem) _events.tryEmit(EngineEvent.Error(null, Exception("Playback stopped"), mediaId))
        }
        registerRemoteCommands
    }

    override suspend fun load(input: MediaInput, startPositionMs: Long) {
        mediaId++
        when (input) {
            is MediaInput.Remote -> {
                val url = NSURL.URLWithString(input.stream.url) ?: run { _events.tryEmit(EngineEvent.Error(null, Exception("Bad stream URL"), mediaId)); return }
                // The stream's headers (YouTube's needs its client's User-Agent) ride on every request AVPlayer makes.
                val asset = AVURLAsset.URLAssetWithURL(url, mapOf<Any?, Any?>("AVURLAssetHTTPHeaderFieldsKey" to input.stream.headers))
                replace(AVPlayerItem(asset = asset))
                if (startPositionMs > 0) seekTo(startPositionMs)
            }
            is MediaInput.LocalFile -> {
                replace(AVPlayerItem(uRL = NSURL.fileURLWithPath(input.path)))
                if (startPositionMs > 0) seekTo(startPositionMs)
            }
            is MediaInput.Offline -> {
                val reader = runCatching { offlineReader(input.trackId) }.getOrNull()
                    ?: run { _events.tryEmit(EngineEvent.Error(null, io.github.velosako3.blossom.core.offline.CacheCorruptedException("saved file missing or unreadable"), mediaId)); return }
                loader?.close()
                val l = OfflineLoader(reader)
                loader = l
                // A made-up scheme, so AVPlayer asks the loader for every byte instead of opening a URL itself.
                val asset = AVURLAsset.URLAssetWithURL(NSURL.URLWithString("blossom-offline://song.m4a")!!, null)
                asset.resourceLoader.setDelegate(l, l.queue)
                replace(AVPlayerItem(asset = asset))
                if (startPositionMs > 0) seekTo(startPositionMs)
            }
        }
    }

    override fun play() = player.play()
    override fun pause() = player.pause()
    override fun seekTo(ms: Long) { player.seekToTime(CMTimeMakeWithSeconds(ms / 1000.0, 1000)) }
    override fun setVolume(v: Float) { player.volume = v.coerceIn(0f, 1f) }

    override fun onTrackChanged(track: Track?) {
        this.track = track
        nowPlayingOwner = this // crossfade: the incoming engine takes over the lock screen
        updateNowPlaying(0, track?.durationMs ?: 0)
    }

    private fun updateNowPlaying(positionMs: Long, durationMs: Long) {
        if (nowPlayingOwner !== this) return
        val t = track ?: run { MPNowPlayingInfoCenter.defaultCenter().nowPlayingInfo = null; return }
        MPNowPlayingInfoCenter.defaultCenter().nowPlayingInfo = mapOf<Any?, Any?>(
            MPMediaItemPropertyTitle to t.title,
            MPMediaItemPropertyArtist to t.artistNames,
            MPMediaItemPropertyPlaybackDuration to (durationMs.takeIf { it > 0 } ?: t.durationMs) / 1000.0,
            MPNowPlayingInfoPropertyElapsedPlaybackTime to positionMs / 1000.0,
        )
    }

    override fun release() {
        timeObserver?.let { player.removeTimeObserver(it) }
        observers.forEach { NSNotificationCenter.defaultCenter.removeObserver(it) }
        player.pause()
        player.replaceCurrentItemWithPlayerItem(null)
    }

    companion object {
        /** Lock screen and Control Center commands ("play", "pause", "toggle", "next", "previous"), routed to the app's player. */
        var remote: ((String) -> Unit)? = null
        private var nowPlayingOwner: AvPlayerEngine? = null

        /** For the simulator smoke test: what AVPlayer itself reports (status, time, error). */
        fun debugState(): String = nowPlayingOwner?.let { e ->
            val item = e.player.currentItem
            "avplayer rate=${e.player.rate} control=${e.player.timeControlStatus} reason=${e.player.reasonForWaitingToPlay} " +
                "item=${item?.status} time=${CMTimeGetSeconds(e.player.currentTime())} error=${item?.error?.localizedDescription}"
        } ?: "avplayer none"

        /** Once per process, however many engines (crossfade uses two). */
        private val registerRemoteCommands: Unit by lazy {
            val commands = MPRemoteCommandCenter.sharedCommandCenter()
            commands.playCommand.addTargetWithHandler { remote?.invoke("play"); MPRemoteCommandHandlerStatusSuccess }
            commands.pauseCommand.addTargetWithHandler { remote?.invoke("pause"); MPRemoteCommandHandlerStatusSuccess }
            commands.togglePlayPauseCommand.addTargetWithHandler { remote?.invoke("toggle"); MPRemoteCommandHandlerStatusSuccess }
            commands.nextTrackCommand.addTargetWithHandler { remote?.invoke("next"); MPRemoteCommandHandlerStatusSuccess }
            commands.previousTrackCommand.addTargetWithHandler { remote?.invoke("previous"); MPRemoteCommandHandlerStatusSuccess }
            Unit
        }
    }
}

/**
 * Feeds AVPlayer a saved song from its encrypted file: answers each byte-range request with decrypted bytes, on its
 * own serial queue (the reader isn't thread-safe). Saved songs on iOS are AAC in MP4 (the iPhone client's streams).
 */
@OptIn(ExperimentalForeignApi::class)
private class OfflineLoader(private val reader: io.github.velosako3.blossom.core.offline.DecryptingReader) :
    platform.darwin.NSObject(), platform.AVFoundation.AVAssetResourceLoaderDelegateProtocol {
    val queue = platform.darwin.dispatch_queue_create("blossom.offline", null)

    override fun resourceLoader(
        resourceLoader: platform.AVFoundation.AVAssetResourceLoader,
        shouldWaitForLoadingOfRequestedResource: platform.AVFoundation.AVAssetResourceLoadingRequest,
    ): Boolean {
        val request = shouldWaitForLoadingOfRequestedResource
        request.contentInformationRequest?.let { info ->
            info.contentType = "com.apple.m4a-audio"
            info.contentLength = reader.plainLength
            info.byteRangeAccessSupported = true
        }
        val data = request.dataRequest
        if (data == null) { request.finishLoading(); return true }
        try {
            var position = if (data.requestsAllDataToEndOfResource) data.currentOffset else data.requestedOffset
            val end = if (data.requestsAllDataToEndOfResource) reader.plainLength else minOf(reader.plainLength, data.requestedOffset + data.requestedLength)
            val buffer = ByteArray(64 * 1024)
            while (position < end) {
                val n = reader.read(position, buffer, 0, minOf(buffer.size.toLong(), end - position).toInt())
                if (n <= 0) break
                data.respondWithData(buffer.usePinned { platform.Foundation.NSData.create(bytes = it.addressOf(0), length = n.toULong()) })
                position += n
            }
            request.finishLoading()
        } catch (e: Exception) {
            request.finishLoadingWithError(platform.Foundation.NSError.errorWithDomain("blossom.offline", 1, null))
        }
        return true
    }

    fun close() = runCatching { reader.close() }
}
