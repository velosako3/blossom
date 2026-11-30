// SPDX-License-Identifier: AGPL-3.0-or-later
// "Share to blossom": takes the shared link (Spotify, YouTube, SoundCloud, a browser) and opens blossom's Import with
// it through blossom://import?u=<link>. Nothing is stored here; the app does the import.
import UIKit
import UniformTypeIdentifiers

final class ShareViewController: UIViewController {
    private var handled = false

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !handled else { return }
        handled = true
        Task { @MainActor in
            if let link = await sharedLink(), let url = importURL(link) { openApp(url) }
            extensionContext?.completeRequest(returningItems: nil)
        }
    }

    private func sharedLink() async -> String? {
        let providers = (extensionContext?.inputItems as? [NSExtensionItem] ?? []).flatMap { $0.attachments ?? [] }
        for p in providers where p.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            if let url = try? await p.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL { return url.absoluteString }
        }
        for p in providers where p.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            if let text = try? await p.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String,
               let link = firstLink(in: text) { return link }
        }
        return nil
    }

    /** The first http(s) link in shared text, or a spotify: URI. */
    private func firstLink(in text: String) -> String? {
        if let r = text.range(of: #"https?://\S+"#, options: .regularExpression) { return String(text[r]) }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.hasPrefix("spotify:") ? trimmed : nil
    }

    private func importURL(_ link: String) -> URL? {
        var c = URLComponents(string: "blossom://import")
        c?.queryItems = [URLQueryItem(name: "u", value: link)]
        return c?.url
    }

    /**
     * Extensions can't open apps through the public API; the responder chain reaches the application object, whose
     * openURL:options:completionHandler: is called through the Objective-C runtime.
     */
    private func openApp(_ url: URL) {
        typealias Open = @convention(c) (AnyObject, Selector, NSURL, NSDictionary, AnyObject?) -> Void
        let selector = NSSelectorFromString("openURL:options:completionHandler:")
        var responder: UIResponder? = self
        while let r = responder {
            if r.responds(to: selector) {
                unsafeBitCast(r.method(for: selector), to: Open.self)(r, selector, url as NSURL, NSDictionary(), nil)
                return
            }
            responder = r.next
        }
    }
}
