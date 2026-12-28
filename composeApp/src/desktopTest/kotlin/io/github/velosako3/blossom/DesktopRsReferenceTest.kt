// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FloatSpringSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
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
import io.github.velosako3.blossom.shell.ShellSlots
import io.github.velosako3.blossom.feature.library.LikedList
import io.github.velosako3.blossom.feature.library.LocalFilesScreen
import io.github.velosako3.blossom.feature.settings.StorageScreen
import io.github.velosako3.blossom.composeApp.resources.Res
import io.github.velosako3.blossom.composeApp.resources.saved_empty
import org.jetbrains.compose.resources.stringResource
import java.awt.Rectangle
import java.awt.Robot
import java.io.File
import java.net.URI
import java.util.concurrent.atomic.AtomicInteger
import javax.imageio.ImageIO
import javax.swing.SwingUtilities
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
        fun page(name: String, width: Int, height: Int, content: @Composable () -> Unit) = runDesktopComposeUiTest(width, height) {
            setContent {
                BlossomTheme(darkTheme = true, palette = ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = true) {
                    BusyShapes(Modifier.glassBackdropSource())
                    Box(Modifier.fillMaxSize()) { content() }
                }
            }
            waitForIdle()
            save("page_$name")
        }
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
