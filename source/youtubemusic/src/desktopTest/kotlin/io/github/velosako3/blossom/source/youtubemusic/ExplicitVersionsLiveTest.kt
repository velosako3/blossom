// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.youtubemusic

import io.github.velosako3.blossom.core.platform.InMemorySecureStore
import io.github.velosako3.blossom.source.api.SearchFilter
import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

/** Real YouTube Music: a clean upload is swapped for its explicit one. */
class ExplicitVersionsLiveTest {
    @Test fun cleanFindsExplicit() = runBlocking {
        val ytm = YtmSource(InMemorySecureStore(), IosClientStreams())
        val versions = ExplicitVersions(ytm)
        var swapped = 0
        for (q in listOf("kendrick lamar humble", "kanye west power", "eminem lose yourself", "travis scott sicko mode")) {
            val songs = ytm.search(q, SearchFilter.SONGS).songs.take(8)
            println("$q: " + songs.joinToString(" | ") { "${it.title} ${if (it.explicit) "[E]" else ""} ${it.durationMs / 1000}s" })
            val clean = songs.firstOrNull { c -> !c.explicit && songs.any { it.explicit && ExplicitVersions.sameSong(it, c) } } ?: continue
            val twin = versions.of(clean)
            println("  clean ${clean.id} -> $twin")
            assertNotEquals(clean.id, twin)
            swapped++
        }
        val explicit = ytm.search("kendrick lamar humble", SearchFilter.SONGS).songs.first { it.explicit }
        assertTrue(versions.of(explicit) == explicit.id)
        println("swapped $swapped")
    }
}
