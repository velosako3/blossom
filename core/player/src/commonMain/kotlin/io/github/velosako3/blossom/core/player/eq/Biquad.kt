// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player.eq

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin

/**
 * A peaking-EQ biquad (RBJ Audio EQ Cookbook), normalised: b0, b1, b2, a1, a2. [db] at [f0] Hz, octave-wide by
 * default; used where the platform has no equalizer of its own (iOS).
 */
fun peakingBiquad(f0: Double, db: Double, sampleRate: Double, q: Double = 1.41): DoubleArray {
    val a = 10.0.pow(db / 40)
    val w0 = 2 * PI * f0 / sampleRate
    val alpha = sin(w0) / (2 * q)
    val a0 = 1 + alpha / a
    return doubleArrayOf((1 + alpha * a) / a0, -2 * cos(w0) / a0, (1 - alpha * a) / a0, -2 * cos(w0) / a0, (1 - alpha / a) / a0)
}
