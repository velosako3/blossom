// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.core.platform.NetworkMonitor
import io.github.velosako3.blossom.source.api.AudioQuality
import io.github.velosako3.blossom.source.api.TrackUnavailableException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.delay
import kotlinx.coroutines.Job
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Queue + stream resolution + engine. Every command runs serialised under one mutex on [scope].
 *
 * Expired stream URLs (HTTP 403/410 from the engine) are re-resolved and reloaded at the last position, up to
 * [MAX_RERESOLVES] times; after that the track is reported as [PlaybackError.StreamFailed] and skipped.
 * Tracks with no playable input — unsaved while offline, a local file missing here — are skipped. A stream lookup that
 * fails for another reason (a dropped connection) is retried on the same song after [RETRY_DELAYS_MS], then the song is
 * reported and skipped. When nothing in the queue can play offline, the player waits on the song that was up and starts
 * it once the network is back.
 *
 * Crossfade: with [fadeEngine] and a [crossfadeSeconds] setting above 0, the next track starts on the idle engine that
 * many seconds before the current one ends, the two volumes follow [CrossfadeCurve], and the engines swap roles.
 * At 0 (and between neighbours on one album) the next track's stream is resolved ahead so it starts at once.
 */
class DefaultBlossomPlayer(
    engine: PlaybackEngine,
    private val resolver: StreamResolver,
    private val network: NetworkMonitor,
    private val scope: CoroutineScope,
    private val isSavedOffline: (TrackId) -> Boolean = { false },
    private val localPath: (TrackId) -> String? = { null },
    private val radio: suspend (Track) -> List<Track> = { emptyList() },
    private val quality: () -> AudioQuality = { AudioQuality.HIGH },
    private val autoplaySimilar: () -> Boolean = { true },
    private val fadeEngine: PlaybackEngine? = null,
    private val crossfadeSeconds: () -> Int = { 0 },
) : BlossomPlayer {
    private val primary = engine
    /** The engine playing the current track; swaps with [fadeEngine] at each crossfade. */
    private var engine: PlaybackEngine = engine
    private val _activeEngine = MutableStateFlow(engine)
    /** The engine playing the current track (Android points its media session at it). */
    val activeEngine: StateFlow<PlaybackEngine> = _activeEngine.asStateFlow()
    private var volume = 1f
    private var fadeJob: Job? = null
    private var fadingOut: PlaybackEngine? = null
    private var preloadedFor: Int = -1
    /** The track the engine holds, null when the last load found nothing playable. */
    private var loaded: TrackId? = null
    private val _stopAfterCurrent = MutableStateFlow(false)
    override val stopAfterCurrent: StateFlow<Boolean> = _stopAfterCurrent.asStateFlow()

    private val queue = QueueManager()
    private val mutex = Mutex()
    private val _state = MutableStateFlow(PlaybackState())
    override val state: StateFlow<PlaybackState> = _state.asStateFlow()
    private val _progress = MutableStateFlow(PlaybackProgress())
    override val progress: StateFlow<PlaybackProgress> = _progress.asStateFlow()

    /** A deliberate jump (seek, skip, a new track): the lyrics clock snaps to it instead of easing. */
    private fun jumpTo(positionMs: Long, durationMs: Long = _progress.value.durationMs) {
        _progress.update { PlaybackProgress(positionMs, durationMs, nanoTime(), it.seeks + 1) }
    }

    private var wantPlaying = false
    private var reResolves = 0
    private var lastPositionMs = 0L
    /** A later try at the current song after a failed lookup. */
    private var retryJob: Job? = null
    private var retryingFor: TrackId? = null
    private var lookupFailures = 0
    /** The queue stopped only because the network went away: start again when it is back. */
    private var resumeWhenOnline = false

    init {
        scope.launch {
            network.status.map { it.online }.distinctUntilChanged().collect { online ->
                if (online) mutex.withLock {
                    if (resumeWhenOnline && queue.current != null) {
                        resumeWhenOnline = false
                        wantPlaying = true
                        guarded { loadCurrent(lastPositionMs) }
                    }
                }
            }
        }
        scope.launch {
            merge(*listOfNotNull(primary, fadeEngine).map { e -> e.events.map { e to it } }.toTypedArray()).collect { (from, event) ->
                mutex.withLock {
                    // Only the current track's engine speaks; the other one is idle or fading out.
                    if (from !== this@DefaultBlossomPlayer.engine) return@withLock
                    // One bad event (an engine call that throws) must not stop the player from hearing the rest.
                    try { onEvent(event) } catch (e: CancellationException) { throw e } catch (_: Exception) { }
                }
            }
        }
    }

    override suspend fun setQueue(tracks: List<Track>, startIndex: Int, startPositionMs: Long) = mutex.withLock {
        queue.setQueue(tracks, startIndex)
        _state.update { it.copy(error = null) }
        reResolves = 0
        loadCurrent(startPositionMs)
    }

    override fun play() = command {
        val current = queue.current ?: return@command
        wantPlaying = true
        // The current track never loaded (offline, or the source refused it): try again instead of claiming to play.
        if (loaded != current.id) { loadCurrent(lastPositionMs); return@command }
        _state.update { it.copy(isPlaying = true, error = null) }
        engine.play()
    }

    override fun pause() = command {
        endFade()
        cancelRetry()
        resumeWhenOnline = false
        wantPlaying = false
        _state.update { it.copy(isPlaying = false) }
        engine.pause()
    }

    override fun seekTo(positionMs: Long) = command {
        endFade()
        lastPositionMs = positionMs
        jumpTo(positionMs)
        engine.seekTo(positionMs)
    }

    override fun next() = command { advance(userInitiated = true) }

    override fun previous() = command {
        when (val move = queue.previous(_progress.value.positionMs)) {
            QueueMove.Restart -> { lastPositionMs = 0; jumpTo(0); engine.seekTo(0) }
            is QueueMove.Moved -> { reResolves = 0; loadCurrent(0) }
            QueueMove.End -> Unit
        }
    }

    override fun skipTo(index: Int) = command {
        if (index in queue.queue.indices) { queue.jumpTo(index); reResolves = 0; _state.update { it.copy(error = null) }; loadCurrent(0) }
    }

    override fun setShuffle(enabled: Boolean) = command { queue.setShuffle(enabled); publish() }
    override fun setRepeat(mode: RepeatMode) = command { queue.repeat = mode; publish() }
    override fun addNext(track: Track) = command { queue.addNext(track); publish() }
    override fun addToQueue(tracks: List<Track>) = command { queue.addToQueue(tracks); publish() }
    override fun moveInQueue(from: Int, to: Int) = command { queue.move(from, to); publish() }
    override fun removeFromQueue(index: Int) = command {
        val wasCurrent = index == queue.currentIndex
        queue.remove(index)
        if (wasCurrent) loadCurrent(0) else publish()
    }
    override fun setVolume(volume: Float) = command {
        this.volume = volume.coerceIn(0f, 1f)
        if (fadeJob?.isActive != true) engine.setVolume(this.volume)
    }

    override fun setStopAfterCurrent(enabled: Boolean) { _stopAfterCurrent.value = enabled }

    /** Both engines, so a crossfade keeps the same sound. */
    override fun setEqualizer(settings: io.github.velosako3.blossom.core.player.eq.EqSettings) = listOfNotNull(primary, fadeEngine).forEach { it.setEqualizer(settings) }

    private fun command(block: suspend () -> Unit) {
        scope.launch { mutex.withLock { guarded(block) } }
    }

    /** A failure inside one command must not take the app down (Android) or leave the player wedged. */
    private suspend fun guarded(block: suspend () -> Unit) {
        try { block() } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }

    private fun cancelRetry() {
        retryJob?.cancel()
        retryJob = null
    }

    private suspend fun onEvent(event: EngineEvent) {
        // Still queued from the media before the last load: ignore (a stale Ended would skip a song).
        if (event.mediaId != 0L && event.mediaId != engine.mediaId) return
        when (event) {
            is EngineEvent.Position -> {
                // Playing again after a recovery: the next expiry starts a fresh count ("2 consecutive failures").
                if (event.positionMs > 0) reResolves = 0
                lastPositionMs = event.positionMs
                val duration = event.durationMs.takeIf { d -> d > 0 } ?: _progress.value.durationMs
                _progress.update { it.copy(positionMs = event.positionMs, durationMs = duration, sampledAtNanos = nanoTime()) }
                // Equal values don't emit: [state] only changes when the engine first reports the real length.
                _state.update { it.copy(durationMs = duration) }
                approachingEnd(event.durationMs - event.positionMs)
            }
            is EngineEvent.Buffering -> _state.update { it.copy(isBuffering = event.buffering) }
            is EngineEvent.Ended -> if (_stopAfterCurrent.compareAndSet(true, false)) {
                wantPlaying = false
                engine.pause()
                _state.update { it.copy(isPlaying = false) }
                publish()
            } else advance(userInitiated = false)
            is EngineEvent.Error -> onError(event)
        }
    }

    private suspend fun onError(event: EngineEvent.Error) {
        val track = queue.current ?: return
        if (reResolves < MAX_RERESOLVES && track.id.kind != SourceKind.LOCAL && !isSavedOffline(track.id)) {
            reResolves++
            runCatching { resolver.invalidate(track) }.onFailure { if (it is CancellationException) throw it }
            loadCurrent(lastPositionMs)
            return
        }
        _state.update { it.copy(error = PlaybackError.StreamFailed(track.id, event.cause?.message ?: event.httpStatus?.let { s -> "HTTP $s" })) }
        reResolves = 0
        // userInitiated: even with repeat ONE a dead stream moves on instead of retrying forever.
        advance(userInitiated = true, keepError = true)
    }

    private suspend fun advance(userInitiated: Boolean, keepError: Boolean = false) {
        if (!keepError) _state.update { it.copy(error = null) }
        when (queue.next(userInitiated)) {
            is QueueMove.Moved -> { reResolves = 0; loadCurrent(0) }
            QueueMove.Restart -> Unit
            QueueMove.End -> {
                val last = queue.current
                val more = if (last != null && queue.repeat == RepeatMode.OFF && autoplaySimilar()) {
                    runCatching { radio(last) }.onFailure { if (it is CancellationException) throw it }.getOrDefault(emptyList())
                        .filter { candidate -> queue.queue.none { it.id == candidate.id } }
                } else emptyList()
                if (more.isNotEmpty()) {
                    queue.append(more)
                    queue.next()
                    reResolves = 0
                    loadCurrent(0)
                } else {
                    wantPlaying = false
                    engine.pause()
                    _state.update { it.copy(isPlaying = false) }
                    jumpTo(0)
                    publish()
                }
            }
        }
    }

    /** The track that plays after the current one ends on its own, without moving the queue. */
    private fun upNext(): Track? = when {
        queue.repeat == RepeatMode.ONE -> null
        queue.currentIndex < queue.queue.lastIndex -> queue.queue[queue.currentIndex + 1]
        queue.repeat == RepeatMode.ALL -> queue.queue.firstOrNull()
        else -> null
    }

    /** On every tick: resolve the next stream ahead (once per track), and near the end start the crossfade. */
    private suspend fun approachingEnd(remainingMs: Long) {
        if (remainingMs <= 0 || fadeJob?.isActive == true || !wantPlaying || _stopAfterCurrent.value) return
        val current = queue.current ?: return
        val next = upNext() ?: return
        val seconds = crossfadeSeconds()
        // The idle engine: after each crossfade the two swap roles.
        val fade = fadeEngine?.let { if (engine === primary) it else primary }
        if (fade != null && shouldCrossfade(current, next, seconds) && remainingMs <= seconds * 1000L) {
            val input = inputFor(next) ?: return // can't play it: the usual end-of-track skip handles it
            queue.next()
            reResolves = 0
            crossfadeTo(next, input, fade, minOf(seconds * 1000L, remainingMs))
            return
        }
        // Resolved as soon as this track plays, not near its end: a skip then starts the next song at once.
        if (preloadedFor != queue.currentIndex && next.id.kind != SourceKind.LOCAL && !isSavedOffline(next.id) && network.status.value.online) {
            preloadedFor = queue.currentIndex
            scope.launch { runCatching { resolver.resolve(next, quality()) } }
        }
    }

    private suspend fun crossfadeTo(next: Track, input: MediaInput, incoming: PlaybackEngine, fadeMs: Long) {
        val outgoing = engine
        engine = incoming
        _activeEngine.value = incoming
        loaded = next.id
        fadingOut = outgoing
        lastPositionMs = 0
        _state.update { it.copy(durationMs = next.durationMs, error = null) }
        jumpTo(0, next.durationMs)
        publish()
        incoming.setVolume(0f)
        incoming.onTrackChanged(next)
        incoming.load(input, 0)
        incoming.play()
        val level = volume
        fadeJob = scope.launch {
            var elapsed = 0L
            while (elapsed < fadeMs) {
                val (out, inc) = CrossfadeCurve.volumes(elapsed, fadeMs)
                outgoing.setVolume(out * level); incoming.setVolume(inc * level)
                delay(FADE_STEP_MS)
                elapsed += FADE_STEP_MS
            }
            mutex.withLock { if (fadingOut === outgoing) endFade() }
        }
    }

    /** Finishes a crossfade at once: the outgoing track stops, the current one plays at full volume. */
    private fun endFade() {
        val out = fadingOut ?: return
        fadingOut = null
        fadeJob?.cancel() // from inside the fade job too: only its own (finished) loop is cancelled
        fadeJob = null
        out.pause()
        out.setVolume(volume)
        engine.setVolume(volume)
    }

    /** Loads the current track, skipping forward past anything with no playable input. */
    private suspend fun loadCurrent(startMs: Long) {
        endFade()
        cancelRetry()
        lastPositionMs = startMs
        val start = queue.currentIndex
        var attempts = queue.queue.size
        while (attempts-- > 0) {
            val track = queue.current ?: break
            when (val found = lookup(track)) {
                is Lookup.Ready -> {
                    retryingFor = null
                    lookupFailures = 0
                    resumeWhenOnline = false
                    _state.update { it.copy(durationMs = track.durationMs, isBuffering = false) }
                    jumpTo(startMs, track.durationMs)
                    publish()
                    engine.onTrackChanged(track)
                    engine.load(found.input, startMs)
                    loaded = track.id
                    if (wantPlaying) engine.play()
                    return
                }
                Lookup.Retry -> { retryLater(track, startMs); return }
                Lookup.Skip -> Unit
            }
            if (queue.next(userInitiated = true) !is QueueMove.Moved || queue.currentIndex == 0 && queue.repeat == RepeatMode.OFF) break
        }
        // Nothing could play. Offline, that's temporary: wait on the song that was up and start it when the network returns.
        if (wantPlaying && !network.status.value.online && start >= 0) {
            resumeWhenOnline = true
            queue.jumpTo(start)
        }
        wantPlaying = false
        loaded = null
        engine.pause()
        _state.update { it.copy(isPlaying = false, isBuffering = false) }
        publish()
    }

    /** The lookup of [track] failed for no reason of its own (a dropped connection): try it again in a moment. */
    private suspend fun retryLater(track: Track, startMs: Long) {
        if (retryingFor != track.id) { retryingFor = track.id; lookupFailures = 0 }
        lookupFailures++
        loaded = null
        engine.pause() // the song before must not play on under the new one's title
        if (lookupFailures > RETRY_DELAYS_MS.size) {
            retryingFor = null
            lookupFailures = 0
            _state.update { it.copy(error = PlaybackError.StreamFailed(track.id, "Couldn't reach the source"), isBuffering = false) }
            advance(userInitiated = true, keepError = true)
            return
        }
        _state.update { it.copy(durationMs = track.durationMs, isBuffering = true) }
        jumpTo(startMs, track.durationMs)
        publish()
        retryJob = scope.launch {
            delay(RETRY_DELAYS_MS[lookupFailures - 1])
            mutex.withLock {
                retryJob = null // loadCurrent cancels a pending retry; this one is running
                if (queue.current?.id == track.id && loaded != track.id && wantPlaying) guarded { loadCurrent(startMs) }
            }
        }
    }

    private sealed interface Lookup {
        data class Ready(val input: MediaInput) : Lookup
        /** Can't play here (removed, unsaved while offline, a missing file): move on. */
        data object Skip : Lookup
        /** The lookup failed on the way (connection, timeout): the song itself may be fine. */
        data object Retry : Lookup
    }

    private suspend fun inputFor(track: Track): MediaInput? = (lookup(track) as? Lookup.Ready)?.input

    private suspend fun lookup(track: Track): Lookup {
        if (track.id.kind == SourceKind.LOCAL) return localPath(track.id)?.let { Lookup.Ready(MediaInput.LocalFile(it)) } ?: Lookup.Skip
        if (isSavedOffline(track.id)) return Lookup.Ready(MediaInput.Offline(track.id))
        if (!network.status.value.online) return Lookup.Skip
        return try {
            Lookup.Ready(MediaInput.Remote(resolver.resolve(track, quality())))
        } catch (e: TrackUnavailableException) {
            _state.update { it.copy(error = PlaybackError.Unavailable(track.id, e.message)) }
            Lookup.Skip
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            if (network.status.value.online) Lookup.Retry else Lookup.Skip
        }
    }

    private fun publish() {
        _state.update {
            it.copy(queue = queue.queue, currentIndex = queue.currentIndex, shuffle = queue.shuffled, repeat = queue.repeat, isPlaying = wantPlaying)
        }
    }

    private companion object {
        const val MAX_RERESOLVES = 2
        const val FADE_STEP_MS = 50L
        val RETRY_DELAYS_MS = longArrayOf(2_000, 5_000, 15_000)
    }
}

private fun nanoTime(): Long = io.github.velosako3.blossom.core.platform.monotonicNanos()
