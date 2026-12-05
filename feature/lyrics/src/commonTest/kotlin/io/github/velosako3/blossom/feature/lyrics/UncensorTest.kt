// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics

import kotlin.test.Test
import kotlin.test.assertEquals

class UncensorTest {
    @Test fun restoresMaskedWords() {
        assertEquals("What the fuck, my nigga", uncensor("What the f**k, my n***a"))
        assertEquals("Shit, BITCH, motherfuckin' asshole", uncensor("S**t, B***H, m********kin' a**hole"))
        assertEquals("he's fucking up", uncensor("he's f***ing up"))
    }

    @Test fun leavesWhatItCannotKnow() {
        assertEquals("**** that", uncensor("**** that"))
        assertEquals("a*b stays", uncensor("a*b stays"))
        assertEquals("no stars here", uncensor("no stars here"))
    }
}
