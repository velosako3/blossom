// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync

import io.github.velosako3.blossom.core.database.BlossomDatabase
import io.github.velosako3.blossom.core.database.LibraryCommands
import io.github.velosako3.blossom.core.database.LibraryProjector
import io.github.velosako3.blossom.core.database.SqlOpLog
import io.github.velosako3.blossom.core.database.inMemoryDatabase
import io.github.velosako3.blossom.core.model.ArtistRef
import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.Track
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.core.model.sync.HybridLogicalClock
import io.github.velosako3.blossom.core.platform.InMemorySecureStore
import io.github.velosako3.blossom.feature.sync.backends.LocalFolderBackend
import io.github.velosako3.blossom.feature.sync.lan.PairCode
import io.github.velosako3.blossom.feature.sync.lan.PairingPayload
import io.github.velosako3.blossom.feature.sync.lan.PeerClient
import io.github.velosako3.blossom.feature.sync.lan.PeerServer
import io.github.velosako3.blossom.feature.sync.lan.PeerSync
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import java.io.File
import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Clock

/**
 * This app and the Rust desktop app pair, sync over the network both ways and through a shared folder. Needs
 * `cargo build -p blossom-sync --example peer` in `desktop-rs/`; without it there is nothing to test against.
 */
class DesktopRsInteropTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    @AfterTest fun stop() = scope.cancel()

    private val db: BlossomDatabase = inMemoryDatabase()
    private val log = SqlOpLog(db, "kotlin", HybridLogicalClock("kotlin", Clock.System))
    private val projector = LibraryProjector(db)
    private val commands = LibraryCommands(log, projector, db)
    private val peers = PeerSync(db, log, projector, InMemorySecureStore(), "kotlin", "Kotlin ✦")
    private fun liked() = db.blossomQueries.likedTracks().executeAsList().map { it.track_id }.sorted().joinToString(" ")
    private suspend fun like(id: String) = commands.like(Track(TrackId.of(SourceKind.YOUTUBE_MUSIC, id), "Song $id", listOf(ArtistRef(null, "A")), null, 180_000, null))

    @Test fun bothUnderstandEachOther(): Unit = runBlocking {
        val peer = File("../../desktop-rs/target/debug/examples/peer")
        if (!peer.exists()) return@runBlocking println("skipped: no ${peer.canonicalPath}")
        val folder = Files.createTempDirectory("interop").toFile()
        val process = ProcessBuilder(peer.path, folder.path).redirectError(ProcessBuilder.Redirect.INHERIT).start()
        val (input, output) = process.outputStream.bufferedWriter() to process.inputStream.bufferedReader()
        fun rust(line: String): String { input.write(line + "\n"); input.flush(); return assertNotNull(output.readLine()) }
        try {
            // Rust pairs with this one's link, and syncs at once.
            val server = PeerServer(peers, scope).also { it.start() }
            val secret = PairingPayload.newSecret()
            server.openPairing(secret)
            like("k1"); rust("like r1")
            assertEquals("Kotlin ✦", rust("pair " + PairingPayload(deviceId = "kotlin", deviceName = "K", hosts = listOf("127.0.0.1"), port = server.port, secret = secret).toQrString()))
            assertEquals("ytm:k1 ytm:r1", liked()); assertEquals(liked(), rust("liked"))
            // Rust starts a session later on.
            like("k2")
            assertEquals("pushed 0 pulled 1 ", rust("sync"))
            // This one pairs with Rust's link and starts a session.
            val shown = rust("show").split('|')
            val paired = PeerClient(peers).pair(assertNotNull(PairingPayload.parse(shown[0])))
            assertEquals("rust" to "Rust ✦", paired.deviceId to paired.name)
            rust("like r2")
            assertEquals(1, PeerClient(peers).sync(paired.host, paired.port, "rust"))
            assertEquals("ytm:k1 ytm:k2 ytm:r1 ytm:r2", liked()); assertEquals(liked(), rust("liked"))
            // And with its words, if it could offer some.
            if (shown[1].isNotEmpty()) {
                val words = assertNotNull(PairCode.decode(rust("show").split('|')[1]))
                val payload = PairingPayload(deviceId = "?", deviceName = words.host, hosts = listOf(words.host), port = PairCode.PORT,
                    secret = kotlin.io.encoding.Base64.UrlSafe.encode(words.secret).trimEnd('='))
                assertEquals("rust", PeerClient(peers).pair(payload).deviceId)
            } else println("no words were shown")
            // Through a folder.
            val shared = Files.createTempDirectory("shared").toFile()
            val engine = SyncEngine(LocalFolderBackend(shared), log, projector, db, "kotlin", "Kotlin ✦")
            like("k3"); rust("like r3")
            assertTrue(engine.syncOnce().errors.isEmpty())
            assertEquals("pushed 3 pulled 1 ", rust("folder ${shared.path}"))
            assertEquals(emptyList(), engine.syncOnce().errors)
            assertEquals("ytm:k1 ytm:k2 ytm:k3 ytm:r1 ytm:r2 ytm:r3", liked()); assertEquals(liked(), rust("liked"))
        } finally {
            process.destroy()
        }
    }
}
