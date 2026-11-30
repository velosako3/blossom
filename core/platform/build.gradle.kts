// SPDX-License-Identifier: AGPL-3.0-or-later
plugins {
    id("blossom.kmp.library")
    id("blossom.ios")
}

kotlin {
    sourceSets {
        // AES-GCM on iOS (CryptoKit); the JVM uses javax.crypto.
        iosMain.dependencies {
            implementation(libs.cryptography.core)
            implementation(libs.cryptography.provider.optimal)
        }
        // Checks the library iOS uses gives byte-for-byte what javax.crypto gives (same file format everywhere).
        getByName("desktopTest").dependencies {
            implementation(libs.cryptography.core)
            implementation(libs.cryptography.provider.jdk)
        }
        getByName("desktopMain").dependencies {
            implementation(libs.java.keyring)
        }
    }
}
