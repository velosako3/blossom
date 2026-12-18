// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

package io.github.velosako3.blossom

import io.github.velosako3.blossom.core.database.iosDatabase
import io.github.velosako3.blossom.core.designsystem.components.installImageLoader
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.offline.OfflineSettingsStore
import io.github.velosako3.blossom.core.platform.IosNetworkMonitor
import io.github.velosako3.blossom.core.platform.IosSecureStore
import io.github.velosako3.blossom.core.platform.SecureStore
import io.github.velosako3.blossom.core.platform.iosPreferenceStore
import io.github.velosako3.blossom.core.player.AvPlayerEngine
import io.github.velosako3.blossom.core.player.DefaultBlossomPlayer
import io.github.velosako3.blossom.core.player.StreamResolver
import io.github.velosako3.blossom.feature.importer.ImportService
import io.github.velosako3.blossom.feature.library.local.DocumentsLocalLibrary
import io.github.velosako3.blossom.feature.sync.backends.DropboxBackend
import io.github.velosako3.blossom.feature.sync.backends.IosOAuth
import io.github.velosako3.blossom.feature.sync.backends.OAuthClient
import io.github.velosako3.blossom.feature.sync.backends.OAuthConfig
import io.github.velosako3.blossom.feature.sync.backends.WebDavBackend
import io.github.velosako3.blossom.feature.sync.lan.BonjourDiscovery
import io.github.velosako3.blossom.feature.sync.ui.BackendKind
import io.github.velosako3.blossom.feature.sync.ui.SyncController
import io.github.velosako3.blossom.source.soundcloud.SoundCloudClient
import io.github.velosako3.blossom.source.soundcloud.SoundCloudImporter
import io.github.velosako3.blossom.source.soundcloud.SoundCloudSource
import io.github.velosako3.blossom.source.spotify.SpotifyCookieAuth
import io.github.velosako3.blossom.source.spotify.SpotifyImporter
import io.github.velosako3.blossom.source.untitled.UntitledClient
import io.github.velosako3.blossom.source.untitled.UntitledImporter
import io.github.velosako3.blossom.source.untitled.UntitledSource
import io.github.velosako3.blossom.source.youtubemusic.InnerTubeYouTubeSource
import io.github.velosako3.blossom.source.youtubemusic.IosClientStreams
import io.github.velosako3.blossom.source.youtubemusic.YtmImporter
import io.github.velosako3.blossom.source.youtubemusic.YtmSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import okio.Path.Companion.toPath
import platform.Foundation.NSApplicationSupportDirectory
import platform.Foundation.NSCachesDirectory
import platform.Foundation.NSFileManager
import platform.Foundation.NSSearchPathForDirectoriesInDomains
import platform.Foundation.NSUserDomainMask
import platform.UIKit.UIDevice
import kotlin.time.Clock

/**
 * The iOS object graph: the same [AppGraph] as Android and desktop, built from iOS pieces (AVPlayer, the iPhone
 * client's AAC streams, Keychain, NWPathMonitor, Bonjour, the Files folder for local songs).
 */
fun createIosGraph(): AppGraph {
    installImageLoader()
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val secure = IosSecureStore()
    val prefs = iosPreferenceStore()
    val network = IosNetworkMonitor()
    val support = dir(NSApplicationSupportDirectory)
    val caches = dir(NSCachesDirectory)
    val streams = IosClientStreams()
    val ytm = YtmSource(secure, streams)
    val youtube = InnerTubeYouTubeSource(streams)
    val soundcloudClient = SoundCloudClient()
    val soundcloud = SoundCloudSource(soundcloudClient, noOpus = true)
    val untitledClient = UntitledClient()
    val untitled = UntitledSource(untitledClient)
    // Unreleased songs from the community trackers (ArtistGrid, yetracker.cc, archive.org).
    val trackerHttp = io.github.velosako3.blossom.source.api.blossomHttpClient(timeoutMs = 120_000)
    val trackerSource = io.github.velosako3.blossom.source.trackers.TrackerSource(io.github.velosako3.blossom.source.trackers.TrackerHosts(trackerHttp))
    val trackerCatalog = io.github.velosako3.blossom.source.trackers.TrackerCatalog(trackerHttp, "$caches/trackers".toPath())
    val localLibrary = DocumentsLocalLibrary(documentsDir, "$caches/artwork", scope)
    val local = LocalFilesHost(
        library = localLibrary,
        // One folder: blossom's own in Files. "Add" copies songs in through the Files picker.
        folders = MutableStateFlow(listOf(documentsDir)),
        addFolder = { pickAudioFiles { scope.launch { localLibrary.rescan() } } },
        removeFolder = {},
    )
    val db = iosDatabase()
    val resolver = StreamResolver(
        mapOf(SourceKind.YOUTUBE_MUSIC to ytm, SourceKind.YOUTUBE to youtube, SourceKind.SOUNDCLOUD to soundcloud, SourceKind.UNTITLED to untitled, SourceKind.TRACKER to trackerSource), Clock.System, io.github.velosako3.blossom.source.youtubemusic.ExplicitVersions(ytm)::of,
    )
    // Application Support, not Caches: iOS may purge caches, and saved songs must stay.
    val offlineSettings = OfflineSettingsStore(prefs, defaultWifiOnly = true)
    val offline = offlineStore(db, "$support/offline".toPath(), secure, resolver, network, offlineSettings.settings, scope)
    val engine = AvPlayerEngine(offlineReader = offline::openReader)
    // The second engine plays the incoming track during a crossfade.
    val fadeEngine = AvPlayerEngine(offlineReader = offline::openReader)
    val player = DefaultBlossomPlayer(
        engine = engine,
        resolver = resolver,
        isSavedOffline = offline::isSaved,
        network = network,
        scope = scope,
        radio = { ytm.radio(it.id) },
        localPath = localLibrary::pathFor,
        fadeEngine = fadeEngine,
        crossfadeSeconds = { prefs.get(CROSSFADE_KEY)?.toIntOrNull() ?: 0 },
        autoplaySimilar = { prefs.get(AUTOPLAY_KEY) != "false" },
    )
    // Lock screen and Control Center buttons drive the app's player.
    AvPlayerEngine.remote = { command ->
        when (command) {
            "play" -> player.play()
            "pause" -> player.pause()
            "toggle" -> if (player.state.value.isPlaying) player.pause() else player.play()
            "next" -> player.next()
            "previous" -> player.previous()
        }
    }
    val graph = AppGraph(
        player, db, prefs.deviceId(), ytm, prefs, network, scope, local,
        shareLink = ::shareText,
        offline = offline,
        offlineSettings = offlineSettings,
        sources = mapOf(SourceKind.YOUTUBE to youtube, SourceKind.SOUNDCLOUD to soundcloud, SourceKind.UNTITLED to untitled, SourceKind.TRACKER to trackerSource),
        trackers = trackerCatalog,
        importers = mapOf(
            ImportService.SPOTIFY to SpotifyImporter(auth = SpotifyCookieAuth({ secure.get(SPOTIFY_COOKIE_KEY) })),
            ImportService.YOUTUBE_MUSIC to YtmImporter(ytm),
            ImportService.SOUNDCLOUD to SoundCloudImporter(soundcloudClient),
            ImportService.UNTITLED to UntitledImporter(untitledClient),
        ),
        syncSetup = iosSyncSetup(secure),
        secure = secure,
    )
    // No self-update on iOS: the update chip opens the release page (AltStore/SideStore update from their source).
    graph.updateAssetPicker = { null }
    debugPlay(graph)
    return graph
}

private fun dir(kind: platform.Foundation.NSSearchPathDirectory): String =
    (NSSearchPathForDirectoriesInDomains(kind, NSUserDomainMask, true).first() as String).also {
        NSFileManager.defaultManager.createDirectoryAtPath(it, true, null, null)
    }

/** Sync on iOS: Dropbox and WebDAV (the owner's choice), plus LAN pairing with Bonjour. */
private fun iosSyncSetup(secure: SecureStore): SyncSetup {
    val dropboxKey = BlossomSecrets.DROPBOX_APP_KEY
    return SyncSetup(
        secure = secure,
        defaultName = UIDevice.currentDevice.name,
        kinds = listOfNotNull(BackendKind.DROPBOX.takeIf { dropboxKey.isNotEmpty() }, BackendKind.WEBDAV),
        connect = { c, interactive ->
            when (c.kind) {
                BackendKind.WEBDAV -> WebDavBackend(c.location, c.username) { secure.get(SyncController.PASSWORD) }
                BackendKind.DROPBOX -> {
                    val o = OAuthClient(OAuthConfig.dropbox(dropboxKey), secure, "dropbox")
                    // Signed out: only a fresh choice (interactive) shows the sign-in sheet.
                    if (o.tokens() == null && !interactive) null else {
                        if (o.tokens() == null) IosOAuth.signIn(o, IosOAuth.dropboxRedirect(dropboxKey))
                        DropboxBackend(o)
                    }
                }
                BackendKind.FOLDER, BackendKind.GOOGLE_DRIVE -> null
            }
        },
        discovery = { BonjourDiscovery() },
    )
}

/**
 * Test hook for the simulator run (ios-smoke workflow): launched with `-debugPlay <query>`, plays the first search
 * result and logs the position every 5 s, so CI can tell that audio really plays.
 */
private fun debugPlay(graph: AppGraph) {
    val args = platform.Foundation.NSProcessInfo.processInfo.arguments.map { it.toString() }
    val query = args.indexOf("-debugPlay").takeIf { it >= 0 }?.let { args.getOrNull(it + 1) } ?: return
    graph.scope.launch {
        val songs = runCatching { graph.ytm.search(query, io.github.velosako3.blossom.source.api.SearchFilter.SONGS).songs }
            .getOrElse { platform.Foundation.NSLog("blossom-debug search failed: $it"); return@launch }
        platform.Foundation.NSLog("blossom-debug playing ${songs.firstOrNull()?.title}")
        graph.player.setQueue(songs.take(3), 0)
        platform.Foundation.NSLog("blossom-debug after load: online=${graph.network.status.value} error=${graph.player.state.value.error}")
        songs.firstOrNull()?.let { t ->
            val r = runCatching { graph.ytm.resolveStream(t.id, io.github.velosako3.blossom.source.api.AudioQuality.HIGH) }
            platform.Foundation.NSLog("blossom-debug resolve: ${r.map { it.url.take(60) }.getOrElse { "${it::class.simpleName}: ${it.message}" }}")
        }
        graph.player.play()
        suspend fun watch() = repeat(6) {
            kotlinx.coroutines.delay(5_000)
            platform.Foundation.NSLog("blossom-debug position ${graph.player.progress.value.positionMs} ms, playing=${graph.player.state.value.isPlaying}, buffering=${graph.player.state.value.isBuffering}, error=${graph.player.state.value.error}; ${AvPlayerEngine.debugState()}")
        }
        watch()
        // YouTube asks datacenter IPs (CI) to sign in; SoundCloud doesn't, so AVPlayer itself is checked there too.
        val sc = graph.sources[io.github.velosako3.blossom.core.model.SourceKind.SOUNDCLOUD] ?: return@launch
        val scSongs = runCatching { sc.search(query, io.github.velosako3.blossom.source.api.SearchFilter.SONGS).songs }.getOrDefault(emptyList())
        platform.Foundation.NSLog("blossom-debug soundcloud playing ${scSongs.firstOrNull()?.title}")
        if (scSongs.isEmpty()) return@launch
        graph.player.setQueue(scSongs.take(3), 0)
        graph.player.play()
        watch()
    }
}
