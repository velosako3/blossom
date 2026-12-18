// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.platform.NetworkMonitor
import io.github.velosako3.blossom.core.platform.NetworkStatus
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import io.github.velosako3.blossom.core.player.RepeatMode

class FakeEngine : PlaybackEngine {
    val loads = mutableListOf<Pair<MediaInput, Long>>()
    var tagEvents = false
    override val mediaId: Long get() = if (tagEvents) loads.size.toLong() else 0
    var playing = false
    override val events = MutableSharedFlow<EngineEvent>(extraBufferCapacity = 64)
    override suspend fun load(input: MediaInput, startPositionMs: Long) { loads += input to startPositionMs }
    override fun play() { playing = true }
    override fun pause() { playing = false }
    override fun seekTo(ms: Long) {}
    override fun setVolume(v: Float) {}
    override fun release() {}
}

class FakeNetwork(online: Boolean = true) : NetworkMonitor {
    override val status = MutableStateFlow(NetworkStatus(online = online, metered = false))
}

@OptIn(ExperimentalCoroutinesApi::class)
class DefaultBlossomPlayerTest {
    private fun TestScope.player(
        engine: FakeEngine,
        network: FakeNetwork = FakeNetwork(),
        saved: Set<String> = emptySet(),
        source: CountingSource = CountingSource(FakeClock()),
    ): DefaultBlossomPlayer {
        val clock = FakeClock()
        val resolver = StreamResolver(mapOf(SourceKind.YOUTUBE_MUSIC to source), clock)
        return DefaultBlossomPlayer(
            engine = engine,
            resolver = resolver,
            network = network,
            scope = backgroundScope,
            isSavedOffline = { it.sourceId in saved },
            radio = { emptyList() },
        )
    }

    @Test fun expiredStreamReResolvesAtSamePosition() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        engine.events.emit(EngineEvent.Position(95_000, 200_000))
        engine.events.emit(EngineEvent.Error(403, null))
        runCurrent()
        val (input, start) = engine.loads.last()
        assertIs<MediaInput.Remote>(input)
        assertTrue(input.stream.url.endsWith("n=2"), input.stream.url)
        assertEquals(95_000, start)
        assertTrue(p.state.value.isPlaying)
        assertEquals(null, p.state.value.error)
    }

    @Test fun playRetriesATrackThatNeverLoaded() = runTest {
        val engine = FakeEngine()
        val network = FakeNetwork(online = false)
        val p = player(engine, network)
        p.setQueue(tracks(1), 0)
        p.play()
        runCurrent()
        // Nothing could load: the player must not claim to be playing.
        assertEquals(0, engine.loads.size)
        assertEquals(false, p.state.value.isPlaying)
        network.status.value = network.status.value.copy(online = true)
        p.play()
        runCurrent()
        assertEquals(1, engine.loads.size)
        assertTrue(engine.playing)
        assertTrue(p.state.value.isPlaying)
    }

    @Test fun positionTicksMoveProgressNotState() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        val before = p.state.value
        engine.events.emit(EngineEvent.Position(10_000, 200_000)); runCurrent()
        engine.events.emit(EngineEvent.Position(10_250, 200_000)); runCurrent()
        // The whole app watches [state]; a tick there redraws every screen four times a second.
        assertTrue(p.state.value === before, "a position tick changed the player state")
        assertEquals(10_250, p.progress.value.positionMs)
        assertEquals(200_000, p.progress.value.durationMs)
        val seeks = p.progress.value.seeks
        p.seekTo(50_000); runCurrent()
        assertEquals(50_000, p.progress.value.positionMs)
        assertEquals(seeks + 1, p.progress.value.seeks)
    }

    @Test fun threeFailuresSurfaceErrorAndSkip() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        repeat(3) {
            engine.events.emit(EngineEvent.Error(403, null))
            runCurrent()
        }
        assertIs<PlaybackError.StreamFailed>(p.state.value.error)
        assertEquals(1, p.state.value.currentIndex)
    }

    @Test fun staleEventsFromPreviousMediaAreIgnored() = runTest {
        val engine = FakeEngine().apply { tagEvents = true }
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        val oldId = engine.mediaId
        p.next()
        runCurrent()
        engine.events.emit(EngineEvent.Position(120_000, 200_000, mediaId = oldId))
        engine.events.emit(EngineEvent.Ended(mediaId = oldId))
        runCurrent()
        assertEquals(1, p.state.value.currentIndex)
        assertEquals(0, p.progress.value.positionMs)
    }

    @Test fun repeatOneDeadStreamStillSkips() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.setRepeat(RepeatMode.ONE)
        p.play()
        runCurrent()
        repeat(3) { engine.events.emit(EngineEvent.Error(403, null)); runCurrent() }
        assertEquals(1, p.state.value.currentIndex)
    }

    @Test fun removingLastCurrentTrackStopsEngine() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(1), 0)
        p.play()
        runCurrent()
        p.removeFromQueue(0)
        runCurrent()
        assertEquals(false, engine.playing)
        assertEquals(false, p.state.value.isPlaying)
    }

    @Test fun recoveredExpiriesDoNotAccumulate() = runTest {
        val engine = FakeEngine()
        val p = player(engine)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        repeat(4) {
            engine.events.emit(EngineEvent.Error(403, null)); runCurrent()
            engine.events.emit(EngineEvent.Position(10_000L * (it + 1), 200_000)); runCurrent()
        }
        assertEquals(0, p.state.value.currentIndex)
        assertEquals(null, p.state.value.error)
    }

    // A dropped connection while the next song's stream is looked up: the player waits and tries that song again
    // instead of sitting "playing" in silence (the phone "just stops" after a while).
    @Test fun networkBlipBetweenSongsRetriesTheSameSong() = runTest {
        val engine = FakeEngine()
        val source = CountingSource(FakeClock())
        val p = player(engine, source = source)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        source.failNext = 1
        engine.events.emit(EngineEvent.Ended())
        runCurrent()
        assertEquals(1, p.state.value.currentIndex)
        assertTrue(p.state.value.isPlaying, "still means to play while it waits")
        advanceTimeBy(10_000); runCurrent()
        val (input, _) = engine.loads.last()
        assertIs<MediaInput.Remote>(input)
        assertTrue(input.stream.url.contains("/t1?"), input.stream.url)
        assertTrue(engine.playing)
        assertEquals(null, p.state.value.error)
    }

    @Test fun lookupFailureOnNextDoesNotCrash() = runTest {
        val engine = FakeEngine()
        val source = CountingSource(FakeClock())
        val p = player(engine, source = source)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        source.failNext = 1
        p.next()
        runCurrent()
        advanceTimeBy(10_000); runCurrent()
        assertEquals(1, p.state.value.currentIndex)
        assertTrue(engine.playing)
    }

    @Test fun aSongThatKeepsFailingIsSkippedWithAnError() = runTest {
        val engine = FakeEngine()
        val source = CountingSource(FakeClock())
        val p = player(engine, source = source)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        source.failNext = 4 // every retry of t1 fails; t2 then loads
        engine.events.emit(EngineEvent.Ended())
        runCurrent()
        advanceTimeBy(120_000); runCurrent()
        assertEquals(2, p.state.value.currentIndex)
        assertIs<PlaybackError.StreamFailed>(p.state.value.error)
        assertTrue(engine.playing)
    }

    @Test fun pauseCancelsAPendingRetry() = runTest {
        val engine = FakeEngine()
        val source = CountingSource(FakeClock())
        val p = player(engine, source = source)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        val loads = engine.loads.size
        source.failNext = 1
        engine.events.emit(EngineEvent.Ended())
        runCurrent()
        p.pause()
        runCurrent()
        advanceTimeBy(60_000); runCurrent()
        assertEquals(loads, engine.loads.size)
        assertEquals(false, engine.playing)
    }

    @Test fun losingTheNetworkMidQueueResumesWhenItComesBack() = runTest {
        val engine = FakeEngine()
        val network = FakeNetwork()
        val p = player(engine, network)
        p.setQueue(tracks(3), 0)
        p.play()
        runCurrent()
        network.status.value = network.status.value.copy(online = false)
        engine.events.emit(EngineEvent.Ended())
        runCurrent()
        assertEquals(false, p.state.value.isPlaying)
        assertEquals(1, p.state.value.currentIndex, "waits on the song that was up next")
        network.status.value = network.status.value.copy(online = true)
        runCurrent()
        assertTrue(engine.playing)
        assertTrue(p.state.value.isPlaying)
        assertTrue((engine.loads.last().first as MediaInput.Remote).stream.url.contains("/t1?"))
    }

    @Test fun offlineSkipsUnsavedTracks() = runTest {
        val engine = FakeEngine()
        val p = player(engine, FakeNetwork(online = false), saved = setOf("t1"))
        p.setQueue(tracks(3), 0)
        runCurrent()
        assertEquals(1, p.state.value.currentIndex)
        assertIs<MediaInput.Offline>(engine.loads.single().first)
    }
}
