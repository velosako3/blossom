// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.backends

import kotlinx.coroutines.IO
import io.github.velosako3.blossom.core.platform.secureRandomBytes
import io.github.velosako3.blossom.core.platform.sha256
import io.github.velosako3.blossom.source.api.blossomHttpClient
import io.ktor.client.HttpClient
import io.ktor.client.request.HttpRequestBuilder
import io.ktor.client.request.forms.submitForm
import io.ktor.client.request.request
import io.ktor.client.statement.bodyAsText
import io.ktor.client.statement.readRawBytes
import io.ktor.http.Parameters
import io.ktor.http.URLBuilder
import io.ktor.http.isSuccess
import kotlinx.io.IOException
import kotlin.io.encoding.Base64
import io.github.velosako3.blossom.core.platform.SecureStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/** An OAuth PKCE pair: the verifier stays here, the S256 challenge goes to the provider. */
class Pkce(val verifier: String, val challenge: String) {
    companion object {
        fun generate(): Pkce {
            val bytes = secureRandomBytes(48)
            val url = Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT)
            val verifier = url.encode(bytes)
            val challenge = url.encode(sha256(verifier.encodeToByteArray()))
            return Pkce(verifier, challenge)
        }
    }
}

/** One provider's endpoints and this app's client. [clientSecret] is only for Google's "desktop app" clients. */
data class OAuthConfig(
    val clientId: String,
    val clientSecret: String?,
    val authorizeUrl: String,
    val tokenUrl: String,
    val scopes: List<String>,
) {
    companion object {
        fun googleDrive(clientId: String, clientSecret: String?) = OAuthConfig(
            clientId, clientSecret, "https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token",
            listOf("https://www.googleapis.com/auth/drive.appdata"),
        )
        fun dropbox(appKey: String) = OAuthConfig(appKey, null, "https://www.dropbox.com/oauth2/authorize", "https://api.dropboxapi.com/oauth2/token", emptyList())
    }
}

@Serializable
data class OAuthTokens(val access: String, val refresh: String?, val expiresAtMs: Long)

/**
 * Tokens for one provider, kept in [SecureStore] under `oauth.<key>`. Requests go through [authorized]: an expired
 * access token is refreshed and the request retried once. Without a refresh token (Android's Google sign-in hands out
 * access tokens only) [renew] fetches a new one instead.
 */
class OAuthClient(
    val config: OAuthConfig,
    private val store: SecureStore,
    private val key: String,
    private val http: HttpClient = blossomHttpClient(timeoutMs = 60_000),
    private val renew: (suspend () -> OAuthTokens)? = null,
) {
    private val json = Json { ignoreUnknownKeys = true }
    private val lock = Mutex()

    suspend fun tokens(): OAuthTokens? = store.get("oauth.$key")?.let { runCatching { json.decodeFromString(OAuthTokens.serializer(), it) }.getOrNull() }
    suspend fun save(t: OAuthTokens) = store.put("oauth.$key", json.encodeToString(OAuthTokens.serializer(), t))
    suspend fun signOut() = store.remove("oauth.$key")

    /** The browser URL that starts sign-in. Google and Dropbox each ignore the other's "offline" parameter. */
    fun authorizeUrl(pkce: Pkce, redirectUri: String, state: String): String = URLBuilder(config.authorizeUrl).apply {
        parameters.append("client_id", config.clientId)
        parameters.append("redirect_uri", redirectUri)
        parameters.append("response_type", "code")
        parameters.append("code_challenge", pkce.challenge)
        parameters.append("code_challenge_method", "S256")
        parameters.append("state", state)
        if (config.scopes.isNotEmpty()) parameters.append("scope", config.scopes.joinToString(" "))
        parameters.append("access_type", "offline") // Google: hand out a refresh token
        parameters.append("token_access_type", "offline") // Dropbox: the same
    }.buildString()

    /** Trades the code from the redirect for tokens and stores them. */
    suspend fun exchange(code: String, pkce: Pkce, redirectUri: String): OAuthTokens = tokenRequest(
        "grant_type" to "authorization_code", "code" to code, "code_verifier" to pkce.verifier, "redirect_uri" to redirectUri,
    ).also { save(it) }

    private suspend fun refresh(stale: OAuthTokens): OAuthTokens = lock.withLock {
        val current = tokens()
        if (current != null && current.access != stale.access) return current // someone else refreshed meanwhile
        val refresh = stale.refresh ?: return@withLock (renew ?: throw SignInRequired()).invoke().also { save(it) }
        tokenRequest("grant_type" to "refresh_token", "refresh_token" to refresh)
            .let { it.copy(refresh = it.refresh ?: refresh) }
            .also { save(it) }
    }

    /** Runs [request] with a valid bearer token; on 401 refreshes once and retries. */
    suspend fun authorized(request: HttpRequestBuilder.(bearer: String) -> Unit): HttpResult = withContext(Dispatchers.IO) {
        var t = tokens() ?: throw SignInRequired()
        if (t.expiresAtMs < now() + 60_000) t = refresh(t)
        val first = call(t.access, request)
        if (first.code != 401) return@withContext first
        t = refresh(t)
        val second = call(t.access, request)
        if (second.code == 401) throw SignInRequired()
        second
    }

    private suspend fun call(bearer: String, request: HttpRequestBuilder.(bearer: String) -> Unit): HttpResult =
        http.request { request(bearer) }.let { HttpResult(it.status.value, it.readRawBytes()) }

    private fun now() = kotlin.time.Clock.System.now().toEpochMilliseconds()

    private suspend fun tokenRequest(vararg fields: Pair<String, String>): OAuthTokens = withContext(Dispatchers.IO) {
        val form = Parameters.build {
            fields.forEach { (k, v) -> append(k, v) }
            append("client_id", config.clientId)
            config.clientSecret?.let { append("client_secret", it) }
        }
        val r = http.submitForm(config.tokenUrl, form)
        if (r.status.value == 400 || r.status.value == 401) throw SignInRequired()
        if (!r.status.isSuccess()) throw IOException("token endpoint HTTP ${r.status.value}")
        val body = r.bodyAsText()
        val o = json.parseToJsonElement(body) as JsonObject
        val access = (o["access_token"] as? JsonPrimitive)?.content ?: throw IOException("no access token")
        val expires = (o["expires_in"] as? JsonPrimitive)?.longOrNull ?: 3600
        OAuthTokens(access, (o["refresh_token"] as? JsonPrimitive)?.content, now() + expires * 1000)
    }
}

/** Signed out, or the refresh token was revoked: the user has to sign in again. */
class SignInRequired : IOException("sign-in required")

/** A finished request: its status and body (read whole; sync files are small). */
class HttpResult(val code: Int, val body: ByteArray) {
    val isSuccessful: Boolean get() = code in 200..299
    fun text(): String = body.decodeToString()
}
