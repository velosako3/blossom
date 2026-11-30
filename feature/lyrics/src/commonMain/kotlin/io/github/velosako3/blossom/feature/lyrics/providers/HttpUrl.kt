// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics.providers

import io.ktor.http.URLBuilder
import io.ktor.http.Url
import io.ktor.http.takeFrom

/**
 * The few calls of OkHttp's `HttpUrl` the ported providers make (`toHttpUrl().newBuilder().addQueryParameter(…)`,
 * `resolve`), on Ktor's URL types, so BitChord's code stays as written and runs on every platform.
 */
class HttpUrl internal constructor(private val url: Url) {
    fun newBuilder(): Builder = Builder(URLBuilder(url))
    fun resolve(link: String): HttpUrl? = runCatching { HttpUrl(URLBuilder(url).takeFrom(link).build()) }.getOrNull()
    override fun toString(): String = url.toString()

    class Builder internal constructor(private val b: URLBuilder) {
        fun addQueryParameter(name: String, value: String?): Builder = apply { if (value != null) b.parameters.append(name, value) }
        fun build(): HttpUrl = HttpUrl(b.build())
    }

    companion object {
        fun String.toHttpUrl(): HttpUrl = HttpUrl(Url(this))
    }
}
