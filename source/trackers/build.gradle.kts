// SPDX-License-Identifier: AGPL-3.0-or-later
plugins {
    id("blossom.kmp.library")
    id("blossom.serialization")
    id("blossom.ios")
}

kotlin {
    sourceSets {
        commonMain.dependencies {
            api(projects.source.api)
            implementation(projects.source.untitled)
            implementation(libs.okio)
        }
        getByName("desktopTest").dependencies {
            implementation(libs.okhttp.mockwebserver)
        }
    }
}
