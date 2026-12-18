// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

import io.github.velosako3.blossom.core.offline.OfflineSettingsStore
import io.github.velosako3.blossom.core.designsystem.components.installImageLoader
import io.github.velosako3.blossom.core.database.fileDatabase
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.platform.DesktopNetworkMonitor
import io.github.velosako3.blossom.core.platform.DesktopSecureStore
import io.github.velosako3.blossom.core.platform.FilePreferenceStore
import io.github.velosako3.blossom.core.player.DefaultBlossomPlayer
import io.github.velosako3.blossom.core.player.DesktopPlaybackEngine
import io.github.velosako3.blossom.core.player.StreamResolver
import io.github.velosako3.blossom.core.player.media.SystemMediaControls
import io.github.velosako3.blossom.source.youtubemusic.YouTubeSource
import io.github.velosako3.blossom.source.youtubemusic.YouTubeStreams
import io.github.velosako3.blossom.source.youtubemusic.YtmSource
import io.github.velosako3.blossom.vlc.VlcLoader
import io.github.velosako3.blossom.window.desktopAppDataDir
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import io.github.velosako3.blossom.feature.library.local.FolderLocalLibrary
import java.awt.Toolkit
import java.awt.datatransfer.StringSelection
import java.io.File
import kotlin.time.Clock

/** Builds the desktop object graph. libVLC's bundled natives are registered before the engine starts. */
fun createDesktopGraph(): AppGraph {
    VlcLoader.getVerifiedPath()
    installImageLoader()
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val dataDir = desktopAppDataDir()
    val cacheDir = File(dataDir, "cache").apply { mkdirs() }
    val secure = DesktopSecureStore(File(dataDir, "secrets.properties"))
    val prefs = FilePreferenceStore(File(dataDir, "preferences.properties"))
    val network = DesktopNetworkMonitor(scope)
    val streams = YouTubeStreams({ secure.get(YtmSource.COOKIE_KEY) }, cacheDir)
    val ytm = YtmSource(secure, streams)
    val youtube = YouTubeSource(streams)
    val soundcloudClient = io.github.velosako3.blossom.source.soundcloud.SoundCloudClient()
    val soundcloud = io.github.velosako3.blossom.source.soundcloud.SoundCloudSource(soundcloudClient)
    val untitledClient = io.github.velosako3.blossom.source.untitled.UntitledClient()
    val untitled = io.github.velosako3.blossom.source.untitled.UntitledSource(untitledClient)
    // Unreleased songs from the community trackers (ArtistGrid, yetracker.cc, archive.org).
    val trackerHttp = io.github.velosako3.blossom.source.api.blossomHttpClient(timeoutMs = 120_000)
    val trackerSource = io.github.velosako3.blossom.source.trackers.TrackerSource(io.github.velosako3.blossom.source.trackers.TrackerHosts(trackerHttp))
    val trackerCatalog = io.github.velosako3.blossom.source.trackers.TrackerCatalog(trackerHttp, okio.Path.Companion.run { File(cacheDir, "trackers").toOkioPath() })
    val folders = prefs.folderList("local.folders")
    val localLibrary = FolderLocalLibrary(folders.map { l -> l.map(::File) }.stateIn(scope, SharingStarted.Eagerly, folders.value.map(::File)), File(cacheDir, "artwork"), scope)
    val local = LocalFilesHost(
        library = localLibrary,
        folders = folders,
        addFolder = {
            javax.swing.SwingUtilities.invokeLater {
                val chooser = javax.swing.JFileChooser().apply { fileSelectionMode = javax.swing.JFileChooser.DIRECTORIES_ONLY }
                if (chooser.showOpenDialog(null) == javax.swing.JFileChooser.APPROVE_OPTION) {
                    prefs.setFolderList("local.folders", (folders.value + chooser.selectedFile.absolutePath).distinct(), folders)
                }
            }
        },
        removeFolder = { f -> prefs.setFolderList("local.folders", folders.value - f, folders) },
    )
    val db = fileDatabase(File(dataDir, "blossom.db"))
    val resolver = StreamResolver(mapOf(SourceKind.YOUTUBE_MUSIC to ytm, SourceKind.YOUTUBE to youtube, SourceKind.SOUNDCLOUD to soundcloud, SourceKind.UNTITLED to untitled, SourceKind.TRACKER to trackerSource), Clock.System, io.github.velosako3.blossom.source.youtubemusic.ExplicitVersions(ytm)::of)
    val offlineSettings = OfflineSettingsStore(prefs, defaultWifiOnly = false)
    val offline = offlineStore(db, okio.Path.Companion.run { File(dataDir, "offline").toOkioPath() }, secure, resolver, network, offlineSettings.settings, scope)
    val engine = DesktopPlaybackEngine(offlineReader = offline::openReader)
    // The second engine plays the incoming track during a crossfade.
    val fadeEngine = DesktopPlaybackEngine(offlineReader = offline::openReader)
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
    SystemMediaControls(player, scope)
    // Debug hook for hands-on checks: search and play the first song at startup.
    System.getProperty("blossom.debugPlay")?.let { query ->
        scope.launch {
            val songs = runCatching { ytm.search(query).songs }.getOrElse { System.err.println("debugPlay search failed: $it"); emptyList() }
            System.err.println("debugPlay: ${songs.size} songs for '$query'")
            if (songs.isNotEmpty()) { player.setQueue(songs, 0); player.play() }
        }
    }
    val graph = AppGraph(
        player, db, prefs.deviceId(), ytm, prefs, network, scope, local,
        shareLink = { link -> Toolkit.getDefaultToolkit().systemClipboard.setContents(StringSelection(link), null) },
        localLyrics = io.github.velosako3.blossom.feature.lyrics.FileLocalLyricsSource(localLibrary::pathFor),
        desktop = true,
        offline = offline,
        offlineSettings = offlineSettings,
        sources = mapOf(SourceKind.YOUTUBE to youtube, SourceKind.SOUNDCLOUD to soundcloud, SourceKind.UNTITLED to untitled, SourceKind.TRACKER to trackerSource),
        trackers = trackerCatalog,
        importers = mapOf(
            io.github.velosako3.blossom.feature.importer.ImportService.SPOTIFY to io.github.velosako3.blossom.source.spotify.SpotifyImporter(auth = io.github.velosako3.blossom.source.spotify.SpotifyCookieAuth({ secure.get(SPOTIFY_COOKIE_KEY) })),
            io.github.velosako3.blossom.feature.importer.ImportService.YOUTUBE_MUSIC to io.github.velosako3.blossom.source.youtubemusic.YtmImporter(ytm),
            io.github.velosako3.blossom.feature.importer.ImportService.SOUNDCLOUD to io.github.velosako3.blossom.source.soundcloud.SoundCloudImporter(soundcloudClient),
            io.github.velosako3.blossom.feature.importer.ImportService.UNTITLED to io.github.velosako3.blossom.source.untitled.UntitledImporter(untitledClient),
        ),
        syncSetup = desktopSyncSetup(secure),
        secure = secure,
    )
    DiscordPresence(player.state, player.progress, graph.discordEnabled, scope)
    // "Use the system title bar" lives in the window state file, which the window reads at start.
    val windows = io.github.velosako3.blossom.window.WindowStateStore()
    // Updates: a Linux AppImage is swapped in place and restarted; Windows runs the new MSI. Other installs (the .deb,
    // the portable zip) get the release page.
    val appImage = System.getenv("APPIMAGE")?.let(::File)?.takeIf { it.isFile }
    val onWindows = System.getProperty("os.name").lowercase().contains("win")
    graph.updateAssetPicker = { names ->
        when {
            appImage != null -> names.firstOrNull { it.endsWith(".AppImage") }
            onWindows -> names.firstOrNull { it.endsWith(".msi") }
            else -> null
        }
    }
    graph.updateInstaller = io.github.velosako3.blossom.feature.integrations.update.UpdateInstaller { update, progress ->
        val url = requireNotNull(update.assetUrl)
        if (appImage != null) {
            val fresh = File(appImage.parentFile, appImage.name + ".new")
            io.github.velosako3.blossom.feature.integrations.update.downloadUpdate(url, fresh, progress)
            fresh.setExecutable(true)
            // The running copy keeps its own (now unlinked) file; the path holds the new one from here on.
            java.nio.file.Files.move(fresh.toPath(), appImage.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING, java.nio.file.StandardCopyOption.ATOMIC_MOVE)
            ProcessBuilder(appImage.path).start()
        } else {
            val msi = File(System.getProperty("java.io.tmpdir"), update.assetName ?: "blossom-update.msi")
            io.github.velosako3.blossom.feature.integrations.update.downloadUpdate(url, msi, progress)
            ProcessBuilder("msiexec", "/i", msi.path).start()
        }
        kotlin.system.exitProcess(0)
    }
    graph.systemTitleBar = PrefFlow(
        io.github.velosako3.blossom.core.platform.MapPreferenceStore(mapOf("t" to windows.load().systemTitleBar.toString())) { m ->
            windows.save(windows.load().copy(systemTitleBar = m["t"] == "true"))
        },
        "t", false, { it.toBooleanStrictOrNull() },
    )
    Runtime.getRuntime().addShutdownHook(Thread {
        // The play in progress is recorded before the process ends.
        runCatching { kotlinx.coroutines.runBlocking { kotlinx.coroutines.withTimeoutOrNull(2_000) { graph.playTracker.finish() } } }
        // libVLC can hang on release; quitting must not wait for it more than 2 s.
        Thread { runCatching { engine.release() }; runCatching { fadeEngine.release() } }.apply { isDaemon = true; start() }.join(2_000)
    })
    return graph
}

private fun desktopSyncSetup(secure: io.github.velosako3.blossom.core.platform.SecureStore): SyncSetup {
    val googleId = BlossomSecrets.GOOGLE_OAUTH_DESKTOP_CLIENT_ID
    val dropboxKey = BlossomSecrets.DROPBOX_APP_KEY
    val kinds = io.github.velosako3.blossom.feature.sync.ui.BackendKind.entries.filter {
        when (it) {
            io.github.velosako3.blossom.feature.sync.ui.BackendKind.GOOGLE_DRIVE -> googleId.isNotEmpty()
            io.github.velosako3.blossom.feature.sync.ui.BackendKind.DROPBOX -> dropboxKey.isNotEmpty()
            else -> true
        }
    }
    return SyncSetup(
        secure = secure,
        defaultName = runCatching { java.net.InetAddress.getLocalHost().hostName }.getOrNull()?.takeIf { it.isNotBlank() && it != "localhost" } ?: System.getProperty("os.name"),
        kinds = kinds,
        connect = { c, interactive ->
            when (c.kind) {
                io.github.velosako3.blossom.feature.sync.ui.BackendKind.FOLDER -> io.github.velosako3.blossom.feature.sync.backends.LocalFolderBackend(File(c.location))
                io.github.velosako3.blossom.feature.sync.ui.BackendKind.WEBDAV ->
                    io.github.velosako3.blossom.feature.sync.backends.WebDavBackend(c.location, c.username) { secure.get(io.github.velosako3.blossom.feature.sync.ui.SyncController.PASSWORD) }
                io.github.velosako3.blossom.feature.sync.ui.BackendKind.GOOGLE_DRIVE -> {
                    val o = io.github.velosako3.blossom.feature.sync.backends.OAuthClient(
                        io.github.velosako3.blossom.feature.sync.backends.OAuthConfig.googleDrive(googleId, BlossomSecrets.GOOGLE_OAUTH_DESKTOP_CLIENT_SECRET), secure, "gdrive")
                    // Signed out: only a fresh choice (interactive) opens the browser.
                    if (o.tokens() == null && !interactive) null else {
                        if (o.tokens() == null) io.github.velosako3.blossom.feature.sync.backends.DesktopOAuth.signIn(o)
                        io.github.velosako3.blossom.feature.sync.backends.GoogleDriveBackend(o)
                    }
                }
                io.github.velosako3.blossom.feature.sync.ui.BackendKind.DROPBOX -> {
                    val o = io.github.velosako3.blossom.feature.sync.backends.OAuthClient(
                        io.github.velosako3.blossom.feature.sync.backends.OAuthConfig.dropbox(dropboxKey), secure, "dropbox")
                    if (o.tokens() == null && !interactive) null else {
                        if (o.tokens() == null) {
                            io.github.velosako3.blossom.feature.sync.backends.DesktopOAuth.signIn(o,
                                io.github.velosako3.blossom.feature.sync.backends.DesktopOAuth.DROPBOX_PORT, io.github.velosako3.blossom.feature.sync.backends.DesktopOAuth.DROPBOX_PATH)
                        }
                        io.github.velosako3.blossom.feature.sync.backends.DropboxBackend(o)
                    }
                }
            }
        },
        discovery = { io.github.velosako3.blossom.feature.sync.lan.JmDnsDiscovery() },
    )
}
