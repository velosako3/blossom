// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.sync.backends

import io.github.velosako3.blossom.core.platform.secureRandomBytes
import io.ktor.http.Url
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import platform.AuthenticationServices.ASPresentationAnchor
import platform.AuthenticationServices.ASWebAuthenticationPresentationContextProvidingProtocol
import platform.AuthenticationServices.ASWebAuthenticationSession
import platform.Foundation.NSURL
import platform.UIKit.UIApplication
import platform.UIKit.UIWindow
import platform.UIKit.UIWindowScene
import platform.darwin.NSObject
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.io.encoding.Base64

/**
 * iOS sign-in through ASWebAuthenticationSession (Safari's sheet, shared with Safari's own sign-ins). Dropbox
 * redirects to `db-<app key>://1/connect`, the scheme its mobile apps use; the session catches it without any
 * Info.plist entry.
 */
object IosOAuth {
    fun dropboxRedirect(appKey: String) = "db-$appKey://1/connect"

    /** A declined or cancelled sign-in throws [SignInRequired]. */
    suspend fun signIn(client: OAuthClient, redirectUri: String): OAuthTokens {
        val pkce = Pkce.generate()
        val state = Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT).encode(secureRandomBytes(16))
        val url = client.authorizeUrl(pkce, redirectUri, state)
        val callback = withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { c ->
                val anchor = Anchor()
                val session = ASWebAuthenticationSession(NSURL.URLWithString(url)!!, redirectUri.substringBefore("://")) { result, _ ->
                    anchor.hashCode() // keeps the provider alive until the session ends (the session holds it weakly)
                    if (result != null) c.resume(result.absoluteString.orEmpty()) else c.resumeWithException(SignInRequired())
                }
                session.presentationContextProvider = anchor
                session.prefersEphemeralWebBrowserSession = false
                c.invokeOnCancellation { session.cancel() }
                if (!session.start()) c.resumeWithException(SignInRequired())
            }
        }
        val query = Url(callback).parameters
        if (query["state"] != state) throw SignInRequired()
        val code = query["code"] ?: throw SignInRequired() // the user declined
        return client.exchange(code, pkce, redirectUri)
    }

    private class Anchor : NSObject(), ASWebAuthenticationPresentationContextProvidingProtocol {
        override fun presentationAnchorForWebAuthenticationSession(session: ASWebAuthenticationSession): ASPresentationAnchor =
            UIApplication.sharedApplication.connectedScenes.filterIsInstance<UIWindowScene>()
                .flatMap { it.windows.filterIsInstance<UIWindow>() }.firstOrNull { it.isKeyWindow() } ?: UIWindow()
    }
}
