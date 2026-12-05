// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.platform.InMemorySecureStore
import io.github.velosako3.blossom.core.platform.NetworkMonitor
import io.github.velosako3.blossom.core.platform.NetworkStatus
import io.github.velosako3.blossom.core.player.DefaultBlossomPlayer
import io.github.velosako3.blossom.core.player.EngineEvent
import io.github.velosako3.blossom.core.player.MediaInput
import io.github.velosako3.blossom.core.player.PlaybackEngine
import io.github.velosako3.blossom.core.player.StreamResolver
import io.github.velosako3.blossom.source.api.SearchFilter
import io.github.velosako3.blossom.source.youtubemusic.IosClientStreams
import io.github.velosako3.blossom.source.youtubemusic.YtmSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlin.test.Test
import kotlin.test.assertTrue
import kotlin.time.Clock

/** iOS's playback path on the JVM: YouTube Music with the iPhone client's streams reaches the engine. */
class IosPathLiveTest {
    @Test fun searchedSongReachesTheEngine() = runBlocking {
        val loaded = CompletableDeferred<MediaInput>()
        val engine = object : PlaybackEngine {
            override val events = MutableSharedFlow<EngineEvent>()
            override suspend fun load(input: MediaInput, startPositionMs: Long) { loaded.complete(input) }
            override fun play() {}
            override fun pause() {}
            override fun seekTo(ms: Long) {}
            override fun setVolume(v: Float) {}
            override fun release() {}
        }
        val ytm = YtmSource(InMemorySecureStore(), IosClientStreams())
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val network = object : NetworkMonitor { override val status = MutableStateFlow(NetworkStatus(online = true, metered = false)) }
        val player = DefaultBlossomPlayer(engine, StreamResolver(mapOf(SourceKind.YOUTUBE_MUSIC to ytm), Clock.System), network, scope, radio = { ytm.radio(it.id) })
        val songs = ytm.search("daft punk around the world", SearchFilter.SONGS).songs
        println("playing ${songs.first().id} ${songs.first().title}")
        player.setQueue(songs.take(3), 0)
        player.play()
        val input = runCatching { withTimeout(30_000) { loaded.await() } }
        println("loaded: $input; state error=${player.state.value.error}")
        assertTrue(input.isSuccess)
    }
}
