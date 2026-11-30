// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics.providers

import kotlinx.coroutines.IO
import io.ktor.client.HttpClient
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.plugins.timeout
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.HttpMethod
import kotlinx.coroutines.runBlocking

/**
 * The shared HTTP client the ported lyrics providers use (BitChord's `Http.client`), on Ktor so the same code runs
 * on Android, desktop and iOS. The providers call it from background threads and expect an answer back, so
 * [call] blocks; the lookup races them on Dispatchers.IO.
 */
object Http {
    val client: HttpClient by lazy {
        HttpClient {
            install(HttpTimeout) {
                // Close to BitChord's own client (20 s connect, 30 s read): a phone on mobile data needs the time,
                // and the lookup takes answers in priority order, so a slow source costs only itself.
                connectTimeoutMillis = 10_000
                socketTimeoutMillis = 15_000
                requestTimeoutMillis = 20_000
            }
        }
    }

    /** A finished request: the status and (for any status) the body. */
    class Response(val code: Int, val body: String) {
        val isSuccessful: Boolean get() = code in 200..299
    }

    /** One request, blocking the calling thread; null when it fails to connect or times out. */
    fun call(
        url: String,
        headers: Map<String, String> = emptyMap(),
        method: String = "GET",
        body: String? = null,
        timeoutMs: Long = 20_000,
        connectTimeoutMs: Long = 10_000,
    ): Response? = runCatching {
        runBlocking {
            val r = client.request(url) {
                this.method = HttpMethod.parse(method)
                headers.forEach { (k, v) -> header(k, v) }
                if (body != null) setBody(body)
                timeout { requestTimeoutMillis = timeoutMs; connectTimeoutMillis = connectTimeoutMs }
            }
            Response(r.status.value, r.bodyAsText())
        }
    }.getOrNull()
}
