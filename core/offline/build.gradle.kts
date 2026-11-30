// SPDX-License-Identifier: AGPL-3.0-or-later
plugins {
    id("blossom.kmp.library")
    id("blossom.ios")
}

kotlin {
    sourceSets {
        commonMain.dependencies {
            api(projects.core.platform)
            api(projects.core.database)
            api(projects.source.api)
            implementation(libs.sqldelight.coroutines)
            api(libs.okio)
        }
        getByName("desktopTest").dependencies {
            implementation(libs.okhttp)
            implementation(libs.okhttp.mockwebserver)
        }
        androidMain.dependencies {
            implementation(libs.androidx.work)
            implementation(libs.media3.exoplayer)
        }
    }
}
