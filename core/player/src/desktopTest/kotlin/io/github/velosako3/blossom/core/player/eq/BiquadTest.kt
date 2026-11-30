// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player.eq

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.log10
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.test.Test
import kotlin.test.assertTrue

/** The iOS equalizer's filters: each band reaches its gain at its centre and leaves far frequencies alone. */
class BiquadTest {
    private fun responseDb(c: DoubleArray, f: Double, fs: Double): Double {
        val w = 2 * PI * f / fs
        fun mag(x0: Double, x1: Double, x2: Double): Double {
            val re = x0 + x1 * cos(w) + x2 * cos(2 * w)
            val im = -x1 * sin(w) - x2 * sin(2 * w)
            return sqrt(re * re + im * im)
        }
        return 20 * log10(mag(c[0], c[1], c[2]) / mag(1.0, c[3], c[4]))
    }

    @Test fun gainAtCentreAndFlatFarAway() {
        for (fs in listOf(44_100.0, 48_000.0)) for (f0 in EQ_BANDS_HZ) for (db in listOf(-12.0, -3.0, 6.0, 12.0)) {
            val c = peakingBiquad(f0.toDouble(), db, fs)
            val atCentre = responseDb(c, f0.toDouble(), fs)
            assertTrue(abs(atCentre - db) < 0.01, "$f0 Hz $db dB at $fs: $atCentre")
            if (f0 in 250..2000) assertTrue(abs(responseDb(c, f0 * 16.0, fs)) < 0.5 && abs(responseDb(c, f0 / 16.0, fs)) < 0.5, "$f0 Hz leaks")
        }
        val flat = peakingBiquad(1000.0, 0.0, 44_100.0)
        assertTrue(listOf(20.0, 1000.0, 15000.0).all { abs(responseDb(flat, it, 44_100.0)) < 1e-9 })
    }
}
