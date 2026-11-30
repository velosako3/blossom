// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.api

import io.ktor.client.HttpClient
import io.ktor.client.plugins.HttpTimeout

/**
 * The HTTP client sources and services use: Ktor with the platform's engine (OkHttp on Android and desktop, URLSession
 * on iOS), [timeoutMs] for a whole request. Status codes are returned, not thrown (callers check them).
 */
fun blossomHttpClient(timeoutMs: Long = 20_000, followRedirects: Boolean = true): HttpClient = HttpClient {
    this.followRedirects = followRedirects
    install(HttpTimeout) {
        requestTimeoutMillis = timeoutMs
        connectTimeoutMillis = 15_000
    }
}
