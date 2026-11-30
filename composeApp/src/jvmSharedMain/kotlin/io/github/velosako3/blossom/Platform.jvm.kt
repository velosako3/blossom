// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom

internal actual val skipOnboarding: Boolean = System.getProperty("blossom.skipOnboarding") == "true"
