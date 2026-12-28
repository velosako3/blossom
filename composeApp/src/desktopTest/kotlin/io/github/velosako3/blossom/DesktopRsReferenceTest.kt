// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import io.github.velosako3.blossom.feature.sync.lan.PairingPayload
import io.github.velosako3.blossom.feature.sync.ui.DeviceRow
import io.github.velosako3.blossom.feature.sync.ui.PairDeviceScreen
import io.github.velosako3.blossom.feature.sync.ui.PairStatus
import io.github.velosako3.blossom.feature.sync.ui.PairUi
import io.github.velosako3.blossom.feature.sync.ui.SyncSettingsScreen
import io.github.velosako3.blossom.feature.sync.ui.SyncUi
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import io.github.velosako3.blossom.feature.sync.ui.BackendConfig
import io.github.velosako3.blossom.feature.sync.ui.BackendKind
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FloatSpringSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.clickable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.awt.ComposeWindow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asSkiaBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.test.DesktopComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.MouseInjectionScope
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.runDesktopComposeUiTest
import androidx.compose.ui.unit.dp
import coil3.EventListener
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.map.Mapper
import coil3.request.ErrorResult
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import io.github.velosako3.blossom.core.designsystem.background.BlossomBackground
import io.github.velosako3.blossom.core.designsystem.color.ArtworkPalette
import io.github.velosako3.blossom.core.designsystem.components.GlassButton
import io.github.velosako3.blossom.core.designsystem.components.GlassChip
import io.github.velosako3.blossom.core.designsystem.components.GlassIconButton
import io.github.velosako3.blossom.core.designsystem.components.GlassSidebarItem
import io.github.velosako3.blossom.core.designsystem.components.GlassSlider
import io.github.velosako3.blossom.core.designsystem.components.MediaCard
import io.github.velosako3.blossom.core.designsystem.components.MediaRow
import io.github.velosako3.blossom.core.designsystem.glass.GlassQuality
import io.github.velosako3.blossom.core.designsystem.glass.GlassSurface
import io.github.velosako3.blossom.core.designsystem.glass.LocalBarsPadding
import io.github.velosako3.blossom.core.designsystem.glass.glassBackdropSource
import io.github.velosako3.blossom.core.designsystem.theme.BlossomTheme
import io.github.velosako3.blossom.core.model.AlbumRef
import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.core.offline.OfflineSettings
import io.github.velosako3.blossom.core.player.BlossomPlayer
import io.github.velosako3.blossom.core.player.PlaybackProgress
import io.github.velosako3.blossom.core.player.PlaybackState
import io.github.velosako3.blossom.core.player.RepeatMode
import io.github.velosako3.blossom.feature.lyrics.providers.LyricAlignment
import io.github.velosako3.blossom.feature.lyrics.providers.LyricLine
import io.github.velosako3.blossom.feature.lyrics.providers.LyricWord
import io.github.velosako3.blossom.feature.lyrics.ui.panel.PLAYER_GUTTER
import io.github.velosako3.blossom.feature.lyrics.ui.panel.PlaybackPosition
import io.github.velosako3.blossom.feature.lyrics.ui.panel.PlayerSettings
import io.github.velosako3.blossom.feature.lyrics.ui.panel.SyncedLyricsPanel
import io.github.velosako3.blossom.feature.nowplaying.PlayerBar
import io.github.velosako3.blossom.shell.ExpandedShell
import io.github.velosako3.blossom.shell.RightPanel
import io.github.velosako3.blossom.shell.ShellState
import io.github.velosako3.blossom.shell.ShellSlots
import io.github.velosako3.blossom.feature.library.LikedList
import io.github.velosako3.blossom.feature.library.LocalFilesScreen
import io.github.velosako3.blossom.feature.settings.StorageScreen
import io.github.velosako3.blossom.composeApp.resources.Res
import io.github.velosako3.blossom.composeApp.resources.saved_empty
import org.jetbrains.compose.resources.stringResource
import io.github.velosako3.blossom.core.model.EntryStatus
import io.github.velosako3.blossom.core.model.PlaylistEntry
import io.github.velosako3.blossom.core.model.PlaylistId
import io.github.velosako3.blossom.feature.importer.DetectedLink
import io.github.velosako3.blossom.feature.importer.ImportFailure
import io.github.velosako3.blossom.feature.importer.ImportJobId
import io.github.velosako3.blossom.feature.importer.ImportJobState
import io.github.velosako3.blossom.feature.importer.ImportProgress
import io.github.velosako3.blossom.feature.importer.ImportService
import io.github.velosako3.blossom.feature.importer.LinkKind
import io.github.velosako3.blossom.feature.importer.ui.ImportActions
import io.github.velosako3.blossom.feature.importer.ui.ImportContent
import io.github.velosako3.blossom.feature.importer.ui.ImportUi
import io.github.velosako3.blossom.feature.settings.SettingsActions
import io.github.velosako3.blossom.feature.settings.SettingsScreen
import io.github.velosako3.blossom.feature.settings.SettingsUi
import io.github.velosako3.blossom.feature.unreleased.CatalogState
import io.github.velosako3.blossom.feature.unreleased.UnreleasedArtistScreen
import io.github.velosako3.blossom.feature.unreleased.UnreleasedScreen
import io.github.velosako3.blossom.feature.unreleased.UnreleasedViewModel
import io.github.velosako3.blossom.source.trackers.ArtistCatalog
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import io.github.velosako3.blossom.source.trackers.TrackerEra
import io.github.velosako3.blossom.source.trackers.TrackerSong
import io.ktor.client.HttpClient
import io.ktor.client.engine.ProxyBuilder
import io.ktor.client.engine.http
import io.github.velosako3.blossom.core.model.PlayEvent
import io.github.velosako3.blossom.feature.stats.Period
import io.github.velosako3.blossom.feature.stats.StatsCalculator
import io.github.velosako3.blossom.feature.stats.ui.StatsContent
import io.github.velosako3.blossom.feature.stats.ui.StatsUi
import io.github.velosako3.blossom.feature.stats.wrapped.WrappedCard
import io.github.velosako3.blossom.feature.stats.wrapped.WrappedCardView
import io.github.velosako3.blossom.feature.stats.wrapped.WrappedDeckBuilder
import io.github.velosako3.blossom.feature.stats.wrapped.WrappedScreen
import kotlinx.datetime.LocalDateTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toInstant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.serialization.json.Json
import okio.Path.Companion.toOkioPath
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import java.nio.file.Files
import java.awt.Rectangle
import java.awt.Robot
import java.io.File
import java.net.URI
import java.util.concurrent.atomic.AtomicInteger
import javax.imageio.ImageIO
import javax.swing.SwingUtilities
import io.github.velosako3.blossom.core.platform.InMemorySecureStore
import io.github.velosako3.blossom.core.designsystem.theme.ThemeMode
import kotlin.test.Test
import kotlin.test.assertEquals
import io.github.velosako3.blossom.core.player.eq.EqPreset
import io.github.velosako3.blossom.core.player.eq.EqSettings
import io.github.velosako3.blossom.feature.settings.EqualizerScreen
import io.github.velosako3.blossom.navigation.Destination
import io.github.velosako3.blossom.navigation.Navigator
import io.github.velosako3.blossom.navigation.ScreenTopBar
import kotlinx.coroutines.flow.MutableStateFlow
import org.jetbrains.skia.EncodedImageFormat
import org.jetbrains.skia.Image
import org.jetbrains.skiko.GraphicsApi

/**
 * Reference images for the native desktop app in `desktop-rs/`, which renders the same scenes and compares them.
 * Runs only with BLOSSOM_RS_REFERENCE (output folder) and BLOSSOM_RS_COVERS (`covers` made by `m0-fixtures`) set;
 * see `desktop-rs/scripts/render-reference.sh`.
 */
@OptIn(ExperimentalTestApi::class)
class DesktopRsReferenceTest {
    private val out = System.getenv("BLOSSOM_RS_REFERENCE")?.let(::File)
    private val covers = System.getenv("BLOSSOM_RS_COVERS")?.let(::File)

    /** Quality, dark, and how far the grid is scrolled. */
    private val m0Looks = listOf(
        Triple(GlassQuality.FULL, true, listOf(0, 130, 1_777)),
        Triple(GlassQuality.FULL, false, listOf(130)),
        Triple(GlassQuality.REDUCED, true, listOf(130)),
        Triple(GlassQuality.OFF, true, listOf(130)),
    )

    private fun DesktopComposeUiTest.save(name: String) {
        val bitmap = onRoot().captureToImage().asSkiaBitmap()
        val png = Image.makeFromBitmap(bitmap).encodeToData(EncodedImageFormat.PNG)!!.bytes
        out!!.mkdirs()
        File(out, "$name.png").writeBytes(png)
    }

    /** The test backdrop of `SnapshotFixtures`, without its text: stripes, discs and a white bar. */
    @Composable
    private fun BusyShapes(modifier: Modifier) = Canvas(modifier.fillMaxSize()) {
        drawRect(Color(0xFF14121C))
        val stripe = 36f
        val hues = listOf(Color(0xFFE53935), Color(0xFFFFB300), Color(0xFF43A047), Color(0xFF1E88E5), Color(0xFF8E24AA))
        var x = -size.height
        var i = 0
        while (x < size.width) {
            drawLine(hues[i % hues.size].copy(alpha = 0.55f), Offset(x, size.height), Offset(x + size.height, 0f), strokeWidth = stripe / 2)
            x += stripe; i++
        }
        for (k in 0 until 9) {
            drawCircle(hues[k % hues.size], radius = 70f + 18f * (k % 3), center = Offset(90f + k * 120f, 160f + 220f * (k % 3)))
        }
        drawRect(Color.White, Offset(size.width * 0.62f, size.height * 0.12f), Size(28f, size.height * 0.76f))
    }

    @Test fun glass() {
        if (out == null) return
        for (quality in GlassQuality.entries) for (dark in listOf(true, false)) runDesktopComposeUiTest(900, 640) {
            setContent {
                BlossomTheme(darkTheme = dark, palette = ArtworkPalette.Default, glassQuality = quality, reduceMotion = true) {
                    Box(Modifier.fillMaxSize()) {
                        BusyShapes(Modifier.glassBackdropSource())
                        GlassSurface(Modifier.offset(60.dp, 50.dp).size(560.dp, 340.dp)) {}
                        GlassSurface(Modifier.offset(60.dp, 430.dp).size(300.dp, 60.dp), shape = RoundedCornerShape(50)) {}
                        GlassSurface(Modifier.offset(420.dp, 430.dp).size(88.dp), shape = CircleShape) {}
                        GlassSurface(Modifier.offset(660.dp, 40.dp).size(200.dp, 560.dp)) {}
                        GlassSurface(Modifier.offset(60.dp, 540.dp).size(44.dp), shape = CircleShape) {}
                    }
                }
            }
            waitForIdle()
            save("glass_${quality.name.lowercase()}_${if (dark) "dark" else "light"}")
        }
    }

    @Test fun background() {
        if (out == null) return
        for (dark in listOf(true, false)) runDesktopComposeUiTest(1280, 720) {
            mainClock.autoAdvance = false
            setContent {
                BlossomTheme(darkTheme = dark, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = false) {
                    BlossomBackground(ArtworkPalette.Default, Modifier.fillMaxSize())
                }
            }
            mainClock.advanceTimeByFrame()
            val start = mainClock.currentTime
            for (at in listOf(0L, 48L, 96L, 144L, 288L, 448L, 5_008L, 12_336L, 19_984L)) {
                mainClock.advanceTimeBy(start + at - mainClock.currentTime)
                save("background_${if (dark) "dark" else "light"}_${at}ms")
            }
        }
    }

    @Test fun m0Scene() {
        if (out == null) return
        for ((quality, dark, scrolls) in m0Looks) {
            for (scroll in scrolls) {
                val done = AtomicInteger(); val failed = AtomicInteger()
                SingletonImageLoader.setUnsafe(
                    ImageLoader.Builder(coil3.PlatformContext.INSTANCE).components {
                        // Coil reads "file:/D:/covers" as the path "/D:/covers", which Windows doesn't have.
                        add(Mapper<String, File> { url, _ -> if (url.startsWith("file:")) File(URI(url)) else null })
                    }.eventListener(object : EventListener() {
                        override fun onSuccess(request: ImageRequest, result: SuccessResult) { done.incrementAndGet() }
                        override fun onError(request: ImageRequest, result: ErrorResult) { failed.incrementAndGet() }
                    }).build(),
                )
                runDesktopComposeUiTest(1920, 1080) {
                    val grid = LazyGridState()
                    setContent { M0Scene(dark, quality, grid) }
                    waitForIdle()
                    runOnIdle { grid.dispatchRawDelta(scroll.toFloat()) }
                    waitForIdle()
                    // Settled once the count of finished loads has stopped moving for a while.
                    var last = -1; var since = System.nanoTime()
                    waitUntil(timeoutMillis = 30_000) {
                        val n = done.get()
                        if (n != last) { last = n; since = System.nanoTime() }
                        failed.get() > 0 || n > 50 && System.nanoTime() - since > 700_000_000L
                    }
                    waitForIdle()
                    assertEquals(0, failed.get(), "covers that failed to load")
                    save("m0_${quality.name.lowercase()}_${if (dark) "dark" else "light"}_scroll$scroll")
                }
            }
        }
    }

    /**
     * Controls while they are used, some milliseconds after the pointer did something. `m0-compare` replays the same
     * steps, frame by frame.
     */
    @Test fun controls() {
        if (out == null) return
        val steps: List<Pair<String, MouseInjectionScope.() -> Unit>> = listOf(
            "press_icon" to { moveTo(Offset(52f, 52f)); press() },
            "press_button" to { moveTo(Offset(170f, 52f)); press() },
            "press_prominent" to { moveTo(Offset(300f, 52f)); press() },
            "press_chip" to { moveTo(Offset(430f, 52f)); press() },
            "press_chosen_chip" to { moveTo(Offset(540f, 52f)); press() },
            "hover_item" to { moveTo(Offset(100f, 170f)) },
            "click_item" to { moveTo(Offset(100f, 170f)); press(); release() },
            "drag_slider" to { moveTo(Offset(400f, 128f)); press(); moveTo(Offset(480f, 128f)) },
            "hover_row" to { moveTo(Offset(400f, 200f)) },
            "press_row" to { moveTo(Offset(400f, 200f)); press() },
            "press_card" to { moveTo(Offset(100f, 300f)); press() },
        )
        for ((name, step) in steps) runDesktopComposeUiTest(640, 460) {
            mainClock.autoAdvance = false
            setContent { Controls() }
            mainClock.advanceTimeBy(1_000)
            onRoot().performMouseInput(step)
            var frame = 0
            for ((ms, frames) in listOf(0 to 0, 16 to 1, 50 to 4, 100 to 7, 150 to 10, 280 to 18, 450 to 29)) {
                while (frame < frames) { mainClock.advanceTimeByFrame(); frame++ }
                save("control_${name}_${ms}ms")
            }
        }
    }

    @Composable
    private fun Controls() {
        var item by remember { mutableStateOf(0) }
        var value by remember { mutableStateOf(0.3f) }
        BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = false) {
            BusyShapes(Modifier.glassBackdropSource())
            Box(Modifier.fillMaxSize()) {
                GlassIconButton({}, Icons.Rounded.PlayArrow, "Play", Modifier.offset(30.dp, 30.dp))
                GlassButton({}, Modifier.offset(100.dp, 30.dp)) { Text("Import playlist") }
                GlassButton({}, Modifier.offset(260.dp, 30.dp), prominent = true) { Text("Play all") }
                GlassChip(false, {}, "Artists", Modifier.offset(390.dp, 34.dp))
                GlassChip(true, {}, "Songs", Modifier.offset(500.dp, 34.dp))
                Column(Modifier.offset(30.dp, 100.dp).width(200.dp)) {
                    GlassSidebarItem("Home", item == 0, { item = 0 }, icon = Icons.Rounded.MusicNote)
                    GlassSidebarItem("Library", item == 1, { item = 1 }, icon = Icons.Rounded.MusicNote)
                }
                GlassSlider(value, { value = it }, Modifier.offset(300.dp, 112.dp).width(300.dp))
                Box(Modifier.offset(260.dp, 170.dp).width(350.dp)) {
                    MediaRow("Pink + White", "Frank Ocean", null, trailingText = "3:04", onClick = {})
                }
                MediaCard("A title long enough for two lines", "Frank Ocean", null, {}, Modifier.offset(30.dp, 220.dp))
            }
        }
    }

    /** Material's ripple on a row, and a line that is too long passing by. */
    @Test fun ripples() {
        if (out == null) return
        val steps: List<Pair<String, MouseInjectionScope.() -> Unit>> = listOf(
            "hover" to {},
            "press" to { press() },
            "click" to { press(); release() },
        )
        val scene: @Composable () -> Unit = {
            BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = false) {
                BusyShapes(Modifier.glassBackdropSource())
                Box(Modifier.fillMaxSize()) {
                    Box(Modifier.offset(30.dp, 30.dp).size(400.dp, 56.dp).clickable {}.padding(20.dp, 14.dp)) {
                        Text("Clear saved lyrics", style = androidx.compose.material3.MaterialTheme.typography.titleMedium)
                    }
                    Text(
                        "Everything In Its Right Place (Live in Oxford)", Modifier.offset(30.dp, 110.dp).width(200.dp).basicMarquee(),
                        style = androidx.compose.material3.MaterialTheme.typography.titleMedium, maxLines = 1,
                    )
                }
            }
        }
        for ((name, step) in steps) runDesktopComposeUiTest(460, 160) {
            mainClock.autoAdvance = false
            setContent { scene() }
            mainClock.advanceTimeByFrame()
            onRoot().performMouseInput { moveTo(Offset(100f, 60f)) }
            // Nobody gets to a control and presses it within the same frame; the focus would count as older than the pointer.
            if (name != "hover") repeat(3) { mainClock.advanceTimeByFrame() }
            onRoot().performMouseInput(step)
            var frame = 0
            for ((ms, frames) in listOf(16 to 1, 50 to 4, 100 to 7, 150 to 10, 280 to 18, 450 to 29)) {
                while (frame < frames) { mainClock.advanceTimeByFrame(); frame++ }
                save("ripple_${name}_${ms}ms")
            }
        }
        runDesktopComposeUiTest(460, 160) {
            mainClock.autoAdvance = false
            setContent { scene() }
            var frame = 0
            for ((s, frames) in listOf(1 to 62, 3 to 188, 9 to 563, 14 to 875, 48 to 3000)) {
                while (frame < frames) { mainClock.advanceTimeByFrame(); frame++ }
                save("marquee_${s}s")
            }
        }
    }

    /** The whole window while the panel on the right comes and goes, and while one page gives way to another. */
    @Test fun window() {
        if (out == null) return
        val steps: List<Pair<String, (ShellState, Navigator) -> Unit>> = listOf(
            "panel_opens" to { shell, _ -> shell.rightPanel = RightPanel.QUEUE },
            "panel_closes" to { shell, _ -> shell.rightPanel = null },
            "page" to { _, navigator -> navigator.navigate(Destination.Search) },
        )
        val player = StillPlayer("")
        for ((name, step) in steps) runDesktopComposeUiTest(1000, 640) {
            val shell = ShellState().apply { if (name == "panel_closes") rightPanel = RightPanel.QUEUE }
            val navigator = Navigator()
            val slots = ShellSlots(
                playerBar = { PlayerBar(player, onOpenNowPlaying = {}, onToggleQueue = {}, onToggleLyrics = {}, liked = false, onToggleLike = {}) },
                queuePanel = { Text("Nothing queued.", style = androidx.compose.material3.MaterialTheme.typography.titleMedium) },
                screen = { page ->
                    GlassSurface(Modifier.fillMaxWidth().height(if (page == Destination.Home) 100.dp else 300.dp)) {
                        Text("A page", Modifier.padding(20.dp), style = androidx.compose.material3.MaterialTheme.typography.titleMedium)
                    }
                    true
                },
            )
            mainClock.autoAdvance = false
            setContent {
                BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = false) {
                    BusyShapes(Modifier.glassBackdropSource())
                    ExpandedShell(navigator, slots, shell = shell)
                }
            }
            mainClock.advanceTimeBy(1_000)
            runOnIdle { step(shell, navigator) }
            var frame = 0
            for ((ms, frames) in listOf(16 to 1, 50 to 4, 100 to 7, 150 to 10, 280 to 18, 450 to 29)) {
                while (frame < frames) { mainClock.advanceTimeByFrame(); frame++ }
                save("window_${name}_${ms}ms")
            }
        }
    }

    /** Material's slider as the settings use it: with stops and without, held and disabled. */
    @Test fun sliders() {
        if (out == null) return
        for (dark in listOf(true, false)) runDesktopComposeUiTest(400, 420) {
            setContent {
                BlossomTheme(darkTheme = dark, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = true) {
                    val colors = androidx.compose.material3.SliderDefaults.colors(thumbColor = BlossomTheme.colors.accent, activeTrackColor = BlossomTheme.colors.accent)
                    Column(Modifier.fillMaxSize().background(BlossomTheme.colors.background).padding(20.dp)) {
                        for (value in listOf(0f, 5f, 12f)) androidx.compose.material3.Slider(value, {}, valueRange = 0f..12f, steps = 11, colors = colors)
                        for (value in listOf(-12f, -3.5f, 12f)) androidx.compose.material3.Slider(value, {}, valueRange = -12f..12f, colors = colors)
                        androidx.compose.material3.Slider(6f, {}, enabled = false, valueRange = -12f..12f, colors = colors)
                    }
                }
            }
            onRoot().performMouseInput { moveTo(Offset(60f, 92f)); press(); moveTo(Offset(90f, 92f)) }
            waitForIdle()
            save("sliders_${if (dark) "dark" else "light"}")
        }
    }

    /** Pages, over the test backdrop. */
    @Test fun pages() {
        if (out == null) return
        val rock = EqSettings(enabled = true, preampDb = -3.5f).choose(EqPreset.ROCK)
        val deeper = Navigator().apply { navigate(Destination.Equalizer) }
        page("equalizer", 700, 1000) { EqualizerScreen(rock, {}, topBar = { ScreenTopBar("", deeper) }) }
        val songs = List(4) { i ->
            Track(TrackId.of(SourceKind.YOUTUBE_MUSIC, "s$i"), "Song number $i", listOf(ArtistRef(null, "Artist $i")), AlbumRef(null, "Album $i"), if (i == 2) 0 else 61_000L * (i + 1), null)
        }
        val nothing: (List<Track>, Int, Boolean) -> Unit = { _, _, _ -> }
        page("local_files", 760, 700) { LocalFilesScreen(songs, listOf("/home/me/Music", "/media/disk/More"), nothing, {}, {}, {}) }
        page("local_files_none", 760, 300) { LocalFilesScreen(emptyList(), emptyList(), nothing, {}, {}, {}) }
        page("liked", 760, 500) { LikedList(songs, nothing, isAvailable = { it !== songs[1] && it !== songs[3] }, badge = { if (it === songs[0] || it === songs[2]) SavedIcon() }) }
        page("saved_none", 760, 200) { LikedList(emptyList(), nothing, emptyText = stringResource(Res.string.saved_empty)) }
        val gigabytes = 1_000_000_000L
        page("storage", 760, 760) { StorageScreen(340 * 1_000_000L, OfflineSettings(wifiOnly = true, limitBytes = 5 * gigabytes), {}, {}, topBar = { ScreenTopBar("", deeper) }) }
        page("storage_none", 760, 760) { StorageScreen(0, OfflineSettings(wifiOnly = false), {}, {}, topBar = { ScreenTopBar("", deeper) }) }
        page("notices", 760, 300) { Column(Modifier.fillMaxSize().padding(bottom = 112.dp), Arrangement.spacedBy(8.dp, Alignment.Bottom), Alignment.CenterHorizontally) { OfflineBanner(); StoragePausedBanner() } }
    }

    /** The import page in its states, the catalogues of the trackers, and all of the settings. */
    private fun page(name: String, width: Int, height: Int, act: DesktopComposeUiTest.() -> Unit = {}, content: @Composable () -> Unit) = runDesktopComposeUiTest(width, height) {
        setContent {
            BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = true) {
                BusyShapes(Modifier.glassBackdropSource())
                // The room the player bar takes up in the window.
                CompositionLocalProvider(io.github.velosako3.blossom.core.designsystem.glass.LocalBarsPadding provides 100.dp) { Box(Modifier.fillMaxSize()) { content() } }
            }
        }
        waitForIdle()
        act()
        save("page_$name")
    }

    @Test fun syncPages() {
        if (out == null) return
        val deeper = Navigator().apply { navigate(Destination.Equalizer) }
        val now = kotlin.time.Instant.fromEpochSeconds(1_800_000_000)
        val synced = SyncUi(
            backend = BackendConfig(BackendKind.WEBDAV, "https://dav.example.com/blossom", "velo"), deviceName = "Velo's PC", lastSync = now - 2.minutes, error = "server unreachable",
            devices = listOf(
                DeviceRow("A", "Velo's PC", null, paired = false, isThis = true),
                DeviceRow("B", "Pixel 9", now - 3.hours, paired = true, isThis = false),
                DeviceRow("C", "Laptop", now - 50.hours, paired = false, isThis = false),
            ),
        )
        val sync: @Composable (SyncUi) -> Unit = {
            SyncSettingsScreen(it, BackendKind.entries, { _, _ -> }, {}, {}, {}, {}, {}, now = now, topBar = { ScreenTopBar("", deeper) })
        }
        page("sync", 760, 900) { sync(synced) }
        page("sync_none", 760, 700) { sync(synced.copy(backend = null, devices = synced.devices.take(1))) }
        page("sync_name", 760, 900, { onNode(hasSetTextAction()).performSemanticsAction(SemanticsActions.SetText) { it(androidx.compose.ui.text.AnnotatedString("Desk")) } }) { sync(synced.copy(error = null, lastSync = null)) }
        val payload = PairingPayload(deviceId = "A", deviceName = "Velo's PC", hosts = listOf("192.168.1.20"), port = 53683, secret = "A".repeat(43))
        val words = listOf("bada", "fehi", "jolo", "mipu", "sava", "zezo", "rito", "gane")
        val pair: @Composable (PairStatus) -> Unit = { PairDeviceScreen(PairUi(payload, words, it), canScan = false, {}, {}, topBar = { ScreenTopBar("", deeper) }) }
        val wheel: DesktopComposeUiTest.() -> Unit = { onRoot().performMouseInput { moveTo(Offset(300f, 400f)); scroll(3f); moveTo(Offset(1f, 1f)); exit() }; waitForIdle() }
        page("sync_scrolled", 760, 500, wheel) { sync(synced) }
        page("pair", 760, 800) { pair(PairStatus.Waiting) }
        page("pair_failed", 760, 800) { pair(PairStatus.Failed("the other device couldn't be reached")) }
    }

    /** The cards of a Wrapped, its screen at the end of the story, the stats they come from, and the banner on Home. */
    @Test fun wrapped() {
        if (out == null) return
        java.util.Locale.setDefault(java.util.Locale.UK)
        val london = TimeZone.of("Europe/London")
        val names = listOf("Pink + White" to "Frank Ocean", "Snooze" to "SZA", "Alright" to "Kendrick Lamar", "See You Again" to "Tyler, The Creator", "Bad Habit" to "Steve Lacy", "Cranes in the Sky" to "Solange")
        val albums = listOf("Blonde", "SOS", "To Pimp a Butterfly", "Flower Boy", "Gemini Rights", "A Seat at the Table")
        fun song(i: Int) = Track(TrackId.of(SourceKind.YOUTUBE_MUSIC, "v$i"), names[i].first, listOf(ArtistRef(null, names[i].second)), AlbumRef(null, albums[i]), 210_000, null)
        val plays = (0 until 80).map { n ->
            PlayEvent("p$n", song((n * n) % 6), LocalDateTime(2026, 11, 16 + n % 7, listOf(8, 13, 18, 21, 22, 23, 23)[n % 7], n % 60).toInstant(london), 200_000, counted = n % 7 != 0, deviceId = "d")
        }
        val period = Period.Week(2026, 47, london)
        val stats = StatsCalculator.compute(period, plays, mapOf(StatsCalculator.artistKey(ArtistRef(null, "Frank Ocean")) to LocalDateTime(2025, 3, 1, 0, 0).toInstant(london)), previousTotalMs = 140 * 60_000L)
        val deck = WrappedDeckBuilder.build(stats)
        (deck + WrappedCard.NotEnoughData).forEachIndexed { i, card -> page("wrapped_%02d".format(i), 360, 640) { WrappedCardView(card, Modifier.fillMaxSize()) } }
        page("wrapped_large", 600, 1067) { WrappedCardView(deck[2], Modifier.fillMaxSize()) }
        // Time runs until nothing moves any more, which is on the last card.
        page("wrapped_story", 760, 700) { WrappedScreen(deck, {}, muted = true, onToggleMute = {}) }
        page("stats", 760, 2100) { StatsContent(period, StatsUi.Loaded(stats), {}, {}, {}, {}, hasNext = false) }
        page("stats_none", 760, 500) { StatsContent(period, StatsUi.Empty(period), {}, {}, {}, {}) }
        page("wrapped_banner", 760, 120) { WrappedBanner("Your November in music is ready.") {} }
    }

    @Test fun morePages() {
        if (out == null) return
        val deeper = Navigator().apply { navigate(Destination.Equalizer) }
        val at = kotlin.time.Instant.fromEpochSeconds(1_800_000_000)
        val link = DetectedLink(ImportService.SPOTIFY, LinkKind.PLAYLIST, "https://open.spotify.com/playlist/x")
        fun entry(i: Int, title: String, artist: String, status: EntryStatus) = PlaylistEntry(
            "e$i", if (status == EntryStatus.UNAVAILABLE) null else Track(TrackId.of(SourceKind.YOUTUBE_MUSIC, "v$i"), title, listOf(ArtistRef(null, artist)), null, 200_000, null),
            status, title, artist, "V$i", at, null,
        )
        val entries = listOf(entry(1, "Blinding Lights", "The Weeknd", EntryStatus.MATCHED), entry(2, "Heat Waves", "Glass Animals", EntryStatus.UNCERTAIN), entry(3, "Unreleased Demo", "Some Artist", EntryStatus.UNAVAILABLE))
        val lists = listOf(io.github.velosako3.blossom.core.database.LibraryPlaylistSummary(PlaylistId("p"), "Mix", 3, emptyList(), null))
        fun import(name: String, height: Int, state: ImportUi, text: String = "", clipboard: DetectedLink? = null, entries: List<PlaylistEntry> = emptyList()) = page("import_$name", 760, height) {
            ImportContent(state, text, clipboard, entries, lists, {}, { _, _ -> }, {}, {}, {}, {}, ImportActions({}, {}, {}, {}, { _, _, _ -> }), topBar = { ScreenTopBar("", deeper) })
        }
        fun progress(state: ImportJobState, total: Int, done: Int) = ImportProgress(state, total, done, done - 9, 6, 3, PlaylistId("p"))
        import("idle", 320, ImportUi.Idle, clipboard = link)
        import("not_a_link", 320, ImportUi.NotALink, "something else")
        import("detected", 400, ImportUi.Detected(link), link.canonicalUrl)
        import("duplicate", 400, ImportUi.DuplicateFound(link, PlaylistId("p"), "Mix"), link.canonicalUrl)
        import("running", 460, ImportUi.InProgress(link, ImportJobId("j"), progress(ImportJobState.MATCHING, 300, 142), at), entries = entries)
        import("done", 460, ImportUi.Done(link, PlaylistId("p"), progress(ImportJobState.DONE, 300, 300), at), entries = entries)
        import("song", 360, ImportUi.Done(link, PlaylistId("p"), ImportProgress(ImportJobState.DONE, 1, 1, 1, 0, 0, PlaylistId("p")), at), entries = entries.take(1))
        import("failed", 400, ImportUi.Failed(link, ImportFailure.NEEDS_LOGIN), link.canonicalUrl)

        fun song(title: String, era: String, kind: String, ms: Long, playable: Boolean = true, edit: Boolean = false) =
            TrackerSong(title, "Kanye West", era, kind = kind, durationMs = ms, quality = "CD Quality", links = if (playable) listOf("https://pillows.su/f/" + title.hashCode().toUInt().toString(16).padStart(32, '0')) else emptyList(), edit = edit, source = "ArtistGrid")
        val catalog = ArtistCatalog(
            "Kanye West",
            listOf(
                TrackerEra("Yandhi [V1]", null, null, listOf(song("Bye Bye Baby", "Yandhi [V1]", "OG File", 201_000), song("Alien [V2]", "Yandhi [V1]", "OG File", 0))),
                TrackerEra("DONDA [V1]", null, null, listOf(song("Nitrous [V2]", "DONDA [V1]", "OG File", 201_000), song("Wolves [V3] [Yedit]", "DONDA [V1]", "Full", 244_000, edit = true), song("Rumored Song", "DONDA [V1]", "Rumored", 0, playable = false))),
            ),
            fetchedAtMs = System.currentTimeMillis(),
        )
        val folder = Files.createTempDirectory("unreleased").toFile()
        File(folder, "catalog-kanye-west.json").writeText(Json.encodeToString(ArtistCatalog.serializer(), catalog))
        // Nothing listens there, so that only the seeded catalogue is found.
        val http = HttpClient { engine { proxy = ProxyBuilder.http("http://127.0.0.1:9/") } }
        fun trackers(showAll: Boolean) = UnreleasedViewModel(TrackerCatalog(http, folder.toOkioPath()), MutableStateFlow(showAll), CoroutineScope(SupervisorJob() + Dispatchers.Default)).also { vm ->
            vm.loadArtists()
            while (vm.catalog("Kanye West").value !is CatalogState.Ready || vm.artists.value == null) Thread.sleep(20)
        }
        page("unreleased", 760, 700) { UnreleasedScreen(trackersOnce(::trackers, false), {}, topBar = { ScreenTopBar("", deeper) }) }
        val artist: @Composable (Boolean) -> Unit = { all -> UnreleasedArtistScreen(trackersOnce(::trackers, all), "Kanye West", { _, _, _ -> }, {}, { _, _ -> }, {}, {}, topBar = { ScreenTopBar("", deeper) }) }
        page("unreleased_albums", 900, 700) { artist(false) }
        page("unreleased_open", 900, 900, { onNodeWithText("DONDA [V1]").performSemanticsAction(SemanticsActions.OnClick); waitForIdle() }) { artist(true) }
        page("unreleased_songs", 900, 900, { onNodeWithText("All songs").performClick(); waitForIdle(); onRoot().performMouseInput { moveTo(Offset(1f, 1f)); exit() }; waitForIdle() }) { artist(true) }

        val noActions = java.lang.reflect.Proxy.newProxyInstance(SettingsActions::class.java.classLoader, arrayOf(SettingsActions::class.java)) { _, _, _ -> null } as SettingsActions
        val settings = SettingsUi(crossfadeSeconds = 4, systemTitleBar = false, unreleasedShowAll = true, spotifySignedIn = false, lastFmUser = "someone", lastFmAvailable = true, listenBrainzOn = false, discord = true, updateCheck = true, version = "0", hasSync = true)
        page("settings", 860, 2900) { SettingsScreen(settings, noActions, topBar = { ScreenTopBar("", Navigator()) }) }

        val welcome: @Composable () -> Unit = {
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f))) { io.github.velosako3.blossom.feature.settings.onboarding.OnboardingFlow(ThemeMode.DARK, {}, {}) }
        }
        fun DesktopComposeUiTest.next(vararg buttons: String) = buttons.forEach { onNodeWithText(it).performSemanticsAction(SemanticsActions.OnClick); waitForIdle() }
        page("welcome", 760, 460) { welcome() }
        page("welcome_theme", 760, 460, { next("Get started") }) { welcome() }
        page("welcome_extras", 760, 460, { next("Get started", "Next") }) { welcome() }
        val signIn: @Composable (Account) -> Unit = { AccountSignInScreen(it, InMemorySecureStore(), {}, topBar = { ScreenTopBar("", deeper) }) }
        page("sign_in_spotify", 760, 460) { signIn(Account.SPOTIFY) }
        page("sign_in_refused", 760, 460, { onNode(hasSetTextAction()).performSemanticsAction(SemanticsActions.SetText) { it(androidx.compose.ui.text.AnnotatedString("nothing")) }; waitForIdle(); next("Sign in"); onRoot().performMouseInput { moveTo(Offset(1f, 1f)); exit() }; waitForIdle() }) { signIn(Account.YOUTUBE_MUSIC) }
    }

    @Composable
    private fun trackersOnce(make: (Boolean) -> UnreleasedViewModel, all: Boolean) = remember { make(all) }

    /** A song of `desktop-rs/reference/lyrics`: a line's time and side with its words, `B` before the line that answers it. */
    private fun song(name: String): List<LyricLine> {
        val lines = mutableListOf<LyricLine>()
        fun line(time: Long?, rest: List<String>): LyricLine {
            val words = rest.map { it.substringBefore('@') to it.substringAfter('@', "").split('-') }
            val timed = words.filter { it.second.size == 2 }.map { (word, at) -> LyricWord(at[0].toLong(), at[1].toLong(), word) }
            return LyricLine(time ?: timed.first().startMs, words.joinToString(" ") { it.first }, timed)
        }
        for (row in File(System.getenv("BLOSSOM_RS_LYRICS"), "$name.txt").readLines()) {
            val parts = row.split(' ').filter { it.isNotEmpty() }
            if (parts[0] == "B") {
                lines += lines.removeLast().copy(background = line(null, parts.drop(1)))
            } else {
                lines += line(parts[0].toLong(), parts.drop(2)).copy(alignment = if (parts[1] == "E") LyricAlignment.End else LyricAlignment.Start)
            }
        }
        return lines
    }

    /**
     * The lyrics. The song is paused at a time, so that the frames don't depend on the clock of the machine; the
     * handovers from one line to the next are jumps while it is paused. `m0-compare` replays the same.
     */
    @Test fun lyrics() {
        if (out == null) return
        fun scene(name: String, song: String?, at: Long, jump: Long? = null, moments: List<Pair<Int, Int>> = listOf(0 to 0), still: Boolean = false, off: Boolean = false, looking: Boolean = false) =
            runDesktopComposeUiTest(412, 760) {
                mainClock.autoAdvance = false
                PlayerSettings.reduceAnimation.value = still
                PlayerSettings.reduceDynamicBlur.value = off
                val position = PlaybackPosition().apply { report(at, 1, false) }
                val lines = song?.let(::song).orEmpty()
                setContent {
                    BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = if (off) GlassQuality.OFF else GlassQuality.FULL, reduceMotion = still) {
                        Box(Modifier.fillMaxSize().background(Color(0xFF4A2A5E))) {
                            SyncedLyricsPanel(lines, "song", position, looking = looking, isPlaying = false, onSeekToLine = {}, modifier = Modifier.fillMaxSize().padding(horizontal = PLAYER_GUTTER))
                        }
                    }
                }
                mainClock.advanceTimeByFrame()
                if (!looking) repeat(20) { mainClock.advanceTimeBy(100) }
                if (jump != null) runOnUiThread { position.seeks++; position.report(jump, 2, false) }
                var frame = 0
                for ((ms, frames) in moments) {
                    while (frame < frames) { mainClock.advanceTimeByFrame(); frame++ }
                    save("lyrics_$name" + if (moments.size > 1) "_${ms}ms" else "")
                }
            }
        // Not at 0 ms: between two frames the words already read the new time while everything around them has the old.
        val moments = listOf(16 to 1, 50 to 4, 100 to 7, 150 to 10, 280 to 18, 450 to 29, 650 to 41)
        for (at in listOf(0L, 3_000, 4_000, 5_000, 5_700, 7_650, 10_000, 14_000, 19_000)) scene("words_$at", "words", at)
        scene("duet", "duet", 8_500)
        scene("plain", "plain", 0)
        scene("still", "words", 4_000, still = true)
        scene("off", "words", 4_000, off = true)
        scene("none", null, 0)
        scene("looking", null, 0, moments = listOf(0 to 0, 320 to 20, 960 to 60), looking = true)
        scene("next", "words", 18_600, jump = 21_100, moments = moments)
        scene("gap", "words", 10_500, jump = 11_200, moments = moments)
        scene("back", "words", 27_500, jump = 24_500, moments = moments)
        scene("far", "words", 3_000, jump = 33_100, moments = moments)
        PlayerSettings.reduceAnimation.value = false
        PlayerSettings.reduceDynamicBlur.value = false
    }

    /** Values of Compose's own animations, floats as their bits, for the tests of `desktop-rs/crates/blossom-ui/src/motion.rs`. */
    @Test fun motion() {
        val file = System.getenv("BLOSSOM_RS_MOTION")?.let(::File) ?: return
        fun Float.bits() = toRawBits().toUInt().toString(16)
        fun Color.bits() = toArgb().toUInt().toString(16)
        val lines = mutableListOf<String>()

        val times = listOf(0L, 1, 16, 33, 50, 100, 150, 280, 450, 900)
        for ((damping, stiffness) in listOf(0.8f to 380f, 0.85f to 380f, 1f to 600f, 1f to 1500f, 0.56f to 228f)) {
            for ((from, to, velocity) in listOf(Triple(1f, 0.95f, 0f), Triple(0.95f, 1f, -0.6f), Triple(12f, 18f, 0f), Triple(0f, 700f, 0f), Triple(700f, 0f, 900f), Triple(3f, 3f, 40f))) {
                val spec = FloatSpringSpec(damping, stiffness)
                val duration = spec.getDurationNanos(from, to, velocity) / 1_000_000
                val values = times.joinToString(" ") { spec.getValueFromNanos(it * 1_000_000, from, to, velocity).bits() + ":" + spec.getVelocityFromNanos(it * 1_000_000, from, to, velocity).bits() }
                lines += "spring ${damping.bits()} ${stiffness.bits()} ${from.bits()} ${to.bits()} ${velocity.bits()} $duration $values"
            }
        }
        for (c in listOf(listOf(0.4f, 0f, 0.2f, 1f), listOf(0.41f, 0f, 0.12f, 0.99f))) {
            val easing = CubicBezierEasing(c[0], c[1], c[2], c[3])
            lines += "cubic ${c.joinToString(" ") { it.bits() }} ${(0..100).joinToString(" ") { easing.transform(it / 100f).bits() }}"
        }

        // Animations as they run in a composition, turned round before they have finished.
        val at = listOf(0, 9, 14, 40)
        fun <T> follow(kind: String, targets: List<T>, text: (T) -> String, animate: @Composable (T) -> State<T>) = runDesktopComposeUiTest(100, 100) {
            mainClock.autoAdvance = false
            val target = mutableStateOf(targets.first())
            var state: State<T>? = null
            setContent { state = animate(target.value) }
            mainClock.advanceTimeByFrame()
            val values = (0 until 90).map { frame ->
                at.indexOf(frame).let { if (it >= 0) target.value = targets[(it + 1) % targets.size] }
                mainClock.advanceTimeByFrame()
                "${mainClock.currentTime}:${text(state!!.value)}"
            }
            lines += "$kind ${targets.joinToString(",") { text(it) }} ${at.joinToString(",")} ${values.joinToString(" ")}"
        }
        val spring = spring<Float>(0.8f, 380f)
        follow("follow-spring", listOf(1f, 0.95f), { it.bits() }) { animateFloatAsState(it, spring) }
        follow("follow-tween", listOf(0f, 1f), { it.bits() }) { animateFloatAsState(it, tween(280)) }
        val fills = listOf(Color.Transparent, Color.White.copy(alpha = 0.07f), Color.White.copy(alpha = 0.16f))
        follow("follow-color", fills, { it.bits() }) { animateColorAsState(it, spring(0.8f, 380f)) }
        follow("follow-color", listOf(Color(0xFF2A1B3D), Color(0xFFE86A9A)), { it.bits() }) { animateColorAsState(it, spring(0.8f, 380f)) }
        file.writeText(lines.joinToString("\n", postfix = "\n"))
    }

    /**
     * The same scene in a real window drawn by OpenGL, as people see it: Skia's GPU renderer draws a few things
     * differently from the CPU one used by the tests above. Needs a 1920x1080 display to itself.
     */
    @Test fun m0Window() {
        val out = System.getenv("BLOSSOM_RS_WINDOW_REFERENCE")?.let(::File) ?: return
        out.mkdirs()
        val screen = Rectangle(0, 0, 1920, 1080)
        for ((quality, dark, scrolls) in m0Looks) {
            for (scroll in scrolls) {
                val grid = LazyGridState()
                lateinit var window: ComposeWindow
                SwingUtilities.invokeAndWait {
                    window = ComposeWindow().apply {
                        isUndecorated = true
                        bounds = screen
                        setContent { M0Scene(dark, quality, grid) }
                        isVisible = true
                    }
                }
                Thread.sleep(2_000)
                SwingUtilities.invokeAndWait { grid.dispatchRawDelta(scroll.toFloat()) }
                Thread.sleep(3_000)
                assertEquals(GraphicsApi.OPENGL, window.renderApi)
                val name = "m0_${quality.name.lowercase()}_${if (dark) "dark" else "light"}_scroll$scroll"
                ImageIO.write(Robot().createScreenCapture(screen), "png", File(out, "$name.png"))
                SwingUtilities.invokeAndWait { window.dispose() }
            }
        }
    }

    @Composable
    private fun M0Scene(dark: Boolean, quality: GlassQuality, grid: LazyGridState) {
        val urls = remember { (0 until 200).map { File(covers, "cover_%03d.jpg".format(it)).toURI().toString() } }
        val player = remember { StillPlayer(urls[0]) }
        val slots = remember {
            ShellSlots(
                playerBar = { PlayerBar(player, onOpenNowPlaying = {}, onToggleQueue = {}, onToggleLyrics = {}, liked = false, onToggleLike = {}) },
                screen = {
                    LazyVerticalGrid(
                        GridCells.FixedSize(152.dp), Modifier.fillMaxSize(), grid,
                        contentPadding = PaddingValues(bottom = LocalBarsPadding.current),
                        verticalArrangement = Arrangement.spacedBy(16.dp), horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        items(urls.size) { i -> MediaCard("Cover %03d".format(i + 1), "Artist %02d".format(i % 40 + 1), urls[i], onClick = {}) }
                    }
                    true
                },
            )
        }
        BlossomTheme(darkTheme = dark, palette = ArtworkPalette.Default, glassQuality = quality, reduceMotion = true) {
            Box(Modifier.fillMaxSize()) {
                BlossomBackground(ArtworkPalette.Default, Modifier.fillMaxSize().glassBackdropSource())
                ExpandedShell(remember { Navigator() }, slots)
            }
        }
    }
}

/** A player that is "playing" one track, a third of the way in, and never moves. */
private class StillPlayer(artwork: String) : BlossomPlayer {
    private val track = Track(TrackId("ytm:m0"), "Pink + White", listOf(ArtistRef("UC1", "Frank Ocean")), AlbumRef("MPRE1", "Blonde"), 184_000, artwork)
    override val state = MutableStateFlow(PlaybackState(listOf(track), 0, 184_000, isPlaying = true, shuffle = true, repeat = RepeatMode.ALL))
    override val progress = MutableStateFlow(PlaybackProgress(61_000, 184_000))
    override suspend fun setQueue(tracks: List<Track>, startIndex: Int, startPositionMs: Long) {}
    override fun play() {}
    override fun pause() {}
    override fun seekTo(positionMs: Long) {}
    override fun next() {}
    override fun previous() {}
    override fun skipTo(index: Int) {}
    override fun setShuffle(enabled: Boolean) {}
    override fun setRepeat(mode: RepeatMode) {}
    override fun addNext(track: Track) {}
    override fun addToQueue(tracks: List<Track>) {}
    override fun moveInQueue(from: Int, to: Int) {}
    override fun removeFromQueue(index: Int) {}
    override fun setVolume(volume: Float) {}
}
