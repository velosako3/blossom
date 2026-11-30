// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.integrations.update


/** Installs an [Update] the platform's own way (the APK installer, the AppImage swapped in place, msiexec). */
fun interface UpdateInstaller {
    /** [progress] gets 0..1 while downloading. Throws when the download or install can't start. */
    suspend fun install(update: Update, progress: (Float) -> Unit)
}
