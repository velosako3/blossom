// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.UIKitView
import io.github.velosako3.blossom.composeApp.resources.Res
import io.github.velosako3.blossom.composeApp.resources.signin_confirm
import io.github.velosako3.blossom.composeApp.resources.signin_confirm_hint
import io.github.velosako3.blossom.core.designsystem.components.GlassButton
import io.github.velosako3.blossom.core.platform.SecureStore
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.readValue
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import org.jetbrains.compose.resources.stringResource
import platform.CoreGraphics.CGRectZero
import platform.Foundation.NSHTTPCookie
import platform.Foundation.NSURL
import platform.Foundation.NSURLRequest
import platform.WebKit.WKNavigation
import platform.WebKit.WKNavigationAction
import platform.WebKit.WKNavigationActionPolicy
import platform.WebKit.WKNavigationDelegateProtocol
import platform.WebKit.WKWebView
import platform.WebKit.WKWebViewConfiguration
import platform.WebKit.WKWebsiteDataStore
import platform.darwin.NSObject
import kotlin.coroutines.resume

private const val YTM_ORIGIN_HOST = "music.youtube.com"
private const val YTM_LOGIN = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&prompt=select_account&continue=https%3A%2F%2Fmusic.youtube.com%2F"
private const val SPOTIFY_LOGIN = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F"
private val SPOTIFY_HOSTS = listOf("spotify.com", "scdn.co", "google.com", "gstatic.com", "facebook.com", "apple.com")
private val GOOGLE_HOSTS = listOf("google.com", "youtube.com", "gstatic.com", "googleusercontent.com", "googleapis.com")

/** Mobile Safari's user agent: Google and Spotify serve their normal sign-in to it (not the "insecure browser" page). */
private const val SAFARI_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1"

private fun hostIn(host: String, suffixes: List<String>) = host.lowercase().let { h -> suffixes.any { h == it || h.endsWith(".$it") } }

/** Every cookie in the app's web store (the sign-in pages' jar, kept between launches). */
private suspend fun allCookies(): List<NSHTTPCookie> = suspendCancellableCoroutine { c ->
    WKWebsiteDataStore.defaultDataStore().httpCookieStore.getAllCookies { list -> c.resume(list.orEmpty().filterIsInstance<NSHTTPCookie>()) }
}

/** The Cookie header a request to [host] would carry. */
private fun cookieHeader(cookies: List<NSHTTPCookie>, host: String) =
    cookies.filter { val d = it.domain.trimStart('.'); host == d || host.endsWith(".$d") }.joinToString("; ") { "${it.name}=${it.value}" }

@Composable
actual fun AccountSignInScreen(account: Account, secure: SecureStore, onDone: (Boolean) -> Unit, modifier: Modifier, topBar: @Composable () -> Unit) {
    // YouTube Music: reaching music.youtube.com only enables confirming; the user may still be picking a channel.
    var onMusic by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val delegate = remember {
        object : NSObject(), WKNavigationDelegateProtocol {
            var sent = false
            override fun webView(webView: WKWebView, decidePolicyForNavigationAction: WKNavigationAction, decisionHandler: (WKNavigationActionPolicy) -> Unit) {
                // Only the service's own pages and the identity providers its sign-in hands off to.
                val url = decidePolicyForNavigationAction.request.URL
                val ok = url?.scheme == "about" || (url?.scheme == "https" && hostIn(url.host.orEmpty(), if (account == Account.SPOTIFY) SPOTIFY_HOSTS else GOOGLE_HOSTS))
                decisionHandler(if (ok) WKNavigationActionPolicy.WKNavigationActionPolicyAllow else WKNavigationActionPolicy.WKNavigationActionPolicyCancel)
            }

            override fun webView(webView: WKWebView, didFinishNavigation: WKNavigation?) {
                val host = webView.URL?.host.orEmpty()
                when (account) {
                    Account.YOUTUBE_MUSIC -> onMusic = host == YTM_ORIGIN_HOST
                    Account.SPOTIFY -> if (!sent && host == "open.spotify.com") scope.launch {
                        val token = allCookies().firstOrNull { it.name == "sp_dc" && hostIn(it.domain.trimStart('.'), listOf("spotify.com")) }?.value ?: return@launch
                        if (sent) return@launch
                        sent = true
                        webView.hidden = true // don't flash the web player while closing
                        secure.put(SPOTIFY_COOKIE_KEY, token)
                        onDone(true)
                    }
                }
            }
        }
    }
    Column(modifier.fillMaxSize()) {
        topBar()
        Box(Modifier.weight(1f).fillMaxWidth()) {
            UIKitView(
                factory = {
                    val config = WKWebViewConfiguration().apply { websiteDataStore = WKWebsiteDataStore.defaultDataStore() }
                    WKWebView(frame = CGRectZero.readValue(), configuration = config).apply {
                        customUserAgent = SAFARI_UA
                        allowsBackForwardNavigationGestures = true
                        navigationDelegate = delegate
                        loadRequest(NSURLRequest.requestWithURL(NSURL.URLWithString(if (account == Account.SPOTIFY) SPOTIFY_LOGIN else YTM_LOGIN)!!))
                    }
                },
                modifier = Modifier.fillMaxSize(),
            )
            if (account == Account.YOUTUBE_MUSIC && onMusic) {
                Column(Modifier.align(Alignment.BottomCenter).padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(stringResource(Res.string.signin_confirm_hint), style = MaterialTheme.typography.bodyMedium)
                    GlassButton({
                        scope.launch {
                            val cookies = cookieHeader(allCookies(), YTM_ORIGIN_HOST)
                            if (isYtmCookie(cookies)) { secure.put(Account.YOUTUBE_MUSIC.storeKey(), cookies); onDone(true) }
                        }
                    }, prominent = true) { Text(stringResource(Res.string.signin_confirm)) }
                }
            }
        }
    }
}

actual val spotifySignInSupported: Boolean = true

/** Deletes the service's cookies from the web store (it also holds the other service's sign-in). */
actual fun clearWebSession(account: Account) {
    val store = WKWebsiteDataStore.defaultDataStore().httpCookieStore
    val domains = if (account == Account.SPOTIFY) listOf("spotify.com") else listOf("youtube.com", "google.com")
    store.getAllCookies { list ->
        list.orEmpty().filterIsInstance<NSHTTPCookie>().filter { hostIn(it.domain.trimStart('.'), domains) }.forEach { store.deleteCookie(it, null) }
    }
}

internal actual val skipOnboarding: Boolean = false
