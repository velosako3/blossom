// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.unreleased

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runDesktopComposeUiTest
import io.github.takahirom.roborazzi.captureRoboImage
import io.github.velosako3.blossom.core.designsystem.background.BlossomBackground
import io.github.velosako3.blossom.core.designsystem.color.ArtworkPalette
import io.github.velosako3.blossom.core.designsystem.glass.GlassQuality
import io.github.velosako3.blossom.core.designsystem.glass.glassBackdropSource
import io.github.velosako3.blossom.core.designsystem.theme.BlossomTheme
import io.github.velosako3.blossom.source.trackers.ArtistCatalog
import io.github.velosako3.blossom.source.trackers.TrackerCatalog
import io.github.velosako3.blossom.source.trackers.TrackerEra
import io.github.velosako3.blossom.source.trackers.TrackerSong
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respondError
import io.ktor.http.HttpStatusCode
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.serialization.json.Json
import okio.FileSystem
import okio.Path.Companion.toOkioPath
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Clock

@OptIn(ExperimentalTestApi::class)
class UnreleasedSnapshotTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private fun song(title: String, era: String, kind: String = "OG File", ms: Long = 201_000, link: String? = "https://pillows.su/f/" + title.hashCode().toUInt().toString(16).padStart(32, '0'), edit: Boolean = false) =
        TrackerSong(title, "Kanye West", era, kind = kind, durationMs = ms, quality = "CD Quality", links = listOfNotNull(link), edit = edit, source = "ArtistGrid")

    private val sample = ArtistCatalog(
        "Kanye West",
        listOf(
            TrackerEra("Yandhi [V1]", null, null, listOf(song("Bye Bye Baby", "Yandhi [V1]"), song("Hurricane [V9]", "Yandhi [V1]", "Snippet"), song("Alien [V2]", "Yandhi [V1]", ms = 0))),
            TrackerEra("DONDA [V1]", null, null, listOf(song("Nitrous [V2]", "DONDA [V1]"), song("Up From The Ashes", "DONDA [V1]", "Full", 244_000), song("Wolves [V3] [Yedit]", "DONDA [V1]", "Full", edit = true), song("Rumored Song", "DONDA [V1]", "Rumored", 0, null))),
            TrackerEra("Archive · So Help Me God", null, null, listOf(song("FML", "Archive · So Help Me God", "Full", 255_000))),
        ),
        fetchedAtMs = Clock.System.now().toEpochMilliseconds(),
    )

    /** A catalogue read from a seeded cache; the network answers 503, so nothing live is touched. */
    private fun vm(showAll: Boolean): UnreleasedViewModel {
        val dir = Files.createTempDirectory("unreleased").toFile().toOkioPath()
        FileSystem.SYSTEM.write(dir.resolve("catalog-kanye-west.json")) { writeUtf8(Json.encodeToString(ArtistCatalog.serializer(), sample)) }
        val http = HttpClient(MockEngine { respondError(HttpStatusCode.ServiceUnavailable) })
        return UnreleasedViewModel(TrackerCatalog(http, dir), MutableStateFlow(showAll), scope).also { vm ->
            // Load up front: the loading spinner never idles, so tests start from the loaded state.
            vm.loadArtists()
            val deadline = System.currentTimeMillis() + 10_000
            while ((vm.catalog("Kanye West").value !is CatalogState.Ready || vm.artists.value == null) && System.currentTimeMillis() < deadline) Thread.sleep(20)
        }
    }

    private fun shot(name: String, content: @Composable () -> Unit) = runDesktopComposeUiTest(412, 915) {
        setContent {
            BlossomTheme(true, ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = true) {
                Box(Modifier.fillMaxSize()) { BlossomBackground(ArtworkPalette.Default, Modifier.fillMaxSize().glassBackdropSource()); content() }
            }
        }
        Thread.sleep(1500); waitForIdle()
        onRoot().captureRoboImage("src/desktopTest/snapshots/$name.png")
    }

    @Test fun artist_albums() { val vm = vm(false); shot("unreleased_artist_albums") {
        UnreleasedArtistScreen(vm, "Kanye West", { _, _, _ -> }, {}, { _, _ -> }, {}, {}, topBar = {})
    } }

    @Test fun artists_list() { val vm = vm(false); shot("unreleased_artists") {
        UnreleasedScreen(vm, {}, topBar = {})
    } }

    @Test fun tappingAnAlbumShowsItsSongsAndAllSongsListsThem() = runDesktopComposeUiTest(412, 915) {
        val vm = vm(false)
        setContent { BlossomTheme(true, ArtworkPalette.Default, glassQuality = GlassQuality.FULL, reduceMotion = true) { UnreleasedArtistScreen(vm, "Kanye West", { _, _, _ -> }, {}, { _, _ -> }, {}, {}, topBar = {}) } }
        waitForIdle()
        onNodeWithText("Nitrous [V2]").assertDoesNotExist()
        onNodeWithText("DONDA [V1]").performClick(); waitForIdle()
        onNodeWithText("Nitrous [V2]").assertExists()
        onNodeWithText("Rumored Song").assertDoesNotExist() // not full: hidden by default
        onNodeWithText("All songs").performClick(); waitForIdle()
        onNodeWithText("FML").assertExists()
    }

    @Test fun fullSongsOnlyByDefault() {
        val eras = visibleEras(sample, showAll = false, query = "")
        assertEquals(listOf("Bye Bye Baby", "Alien [V2]", "Nitrous [V2]", "Up From The Ashes", "Wolves [V3] [Yedit]", "FML"), eras.flatMap { it.songs }.map { it.title })
        assertEquals(8, visibleEras(sample, showAll = true, query = "").sumOf { it.songs.size })
        assertEquals(listOf("Nitrous [V2]"), visibleEras(sample, false, "nitro").flatMap { it.songs }.map { it.title })
        assertEquals(3, visibleEras(sample, false, "donda").single().songs.size, "an album name matches its songs")
        assertEquals(5, visibleEras(sample, false, "", hideEdits = true).sumOf { it.songs.size })
    }
}
