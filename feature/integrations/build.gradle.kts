// SPDX-License-Identifier: AGPL-3.0-or-later
plugins {
    id("blossom.kmp.library")
    id("blossom.serialization")
    id("blossom.ios")
}

kotlin {
    sourceSets {
        commonMain.dependencies {
            api(projects.core.platform)
            api(projects.core.model)
            implementation(projects.source.api)
        }
        // Update downloads (Android, desktop): OkHttp into a file.
        getByName("jvmSharedMain").dependencies { implementation(libs.okhttp) }
        getByName("desktopTest").dependencies {
            implementation(libs.okhttp.mockwebserver)
        }
    }
}
