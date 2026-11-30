// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** [text] as a QR code: dark modules on white, with a quiet zone, whatever the theme (scanners need the contrast). */
@Composable
fun QrCode(text: String, description: String, size: Dp = 240.dp, modifier: Modifier = Modifier) {
    val matrix = remember(text) { qrMatrix(text) }
    Box(modifier.background(Color.White, RoundedCornerShape(16.dp)).padding(16.dp).semantics { contentDescription = description }) {
        Canvas(Modifier.size(size)) {
            val cell = this.size.width / matrix.size
            for (y in matrix.indices) for (x in matrix[y].indices) {
                if (matrix[y][x]) drawRect(Color.Black, Offset(x * cell, y * cell), Size(cell + 0.5f, cell + 0.5f))
            }
        }
    }
}

/** [text] as QR modules, rows top to bottom (dark = true), medium error correction, no quiet zone. */
expect fun qrMatrix(text: String): List<BooleanArray>

/** A camera scanner for QR codes; null where there's no camera support (desktop). */
@Composable
expect fun QrScanner(onCode: (String) -> Unit, modifier: Modifier)

expect val hasQrScanner: Boolean
