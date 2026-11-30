// SPDX-License-Identifier: AGPL-3.0-or-later
// blossom's iOS entry point: one full-screen Compose view (the whole app is Kotlin, see composeApp/src/iosMain).
import SwiftUI
import UIKit
import ComposeApp

@main
struct iOSApp: App {
    init() {
        MainViewControllerKt.registerBackgroundSync()
    }

    var body: some Scene {
        WindowGroup {
            ComposeView()
                .ignoresSafeArea()
                // blossom://import?u=… from the share extension, or a link opened with blossom.
                .onOpenURL { url in MainViewControllerKt.handleOpenUrl(url: url.absoluteString) }
        }
    }
}

struct ComposeView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> UIViewController {
        MainViewControllerKt.MainViewController()
    }

    func updateUIViewController(_ uiViewController: UIViewController, context: Context) {}
}
