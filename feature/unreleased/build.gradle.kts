// SPDX-License-Identifier: AGPL-3.0-or-later
plugins {
    id("blossom.compose")
    id("blossom.ios")
}

kotlin {
    sourceSets {
        commonMain.dependencies {
            implementation(projects.core.designsystem)
            api(projects.source.trackers)
        }
        getByName("desktopTest").dependencies {
            implementation(libs.ktor.client.mock)
            implementation(libs.okio)
        }
    }
}
