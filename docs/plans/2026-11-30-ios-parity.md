# iOS parity: the same app on iPhone as on Android

Owner's goal (2026-11-30): the iPhone app has every Android feature and ships publicly. Owner's decisions:
equalizer on iOS yes; updates through an AltStore/SideStore source (no self-update on iOS); sync on iOS is
Dropbox + WebDAV (no Google Drive).

End state: `App` and `AppGraph` live in commonMain. Android, desktop and iOS each build a graph from platform
pieces, and iOS runs the same `App()` as Android. Every module compiles for iOS with real implementations (no stubs).

Rules: each step compiles Android, desktop and iOS (`compileKotlinIosArm64`), keeps `./gradlew desktopTest` green,
and is committed and pushed on its own. Live checks run against the real services from this machine (Ktor code is
shared, so it runs here too).

## Steps

- [x] 1. Lyrics: BitChord's sources (jvmSharedMain, OkHttp + jsoup) become shared code: Ktor for HTTP, Ksoup for
      HTML. `bitChordLyrics()` is used on every platform; `LrcLibLyrics` (iOS stop-gap) is removed.
- [x] 2. Import sources: Spotify, SoundCloud, untitled clients on Ktor (shared). The importer and FindReplacement
      work on iOS.
- [x] 3. Integrations: Last.fm, ListenBrainz and the update checker on Ktor (shared). On iOS the update chip opens
      the AltStore/SideStore source instead of installing.
- [ ] 4. Offline: downloads on Ktor and the chunked AES-GCM cache through cryptography-kotlin (same file format, so
      existing saves still play). Files through okio. iOS plays saved songs through an AVAssetResourceLoader that
      decrypts on the fly.
- [ ] 5. Sync: OAuth PKCE, Dropbox, WebDAV (and Drive on Android/desktop) on Ktor; LAN pairing on ktor-network
      sockets and cryptography-kotlin; peer discovery through Bonjour (NSNetService) on iOS; the QR scanner through
      AVCaptureSession on iOS.
- [ ] 6. App + AppGraph shared: the composeApp jvmSharedMain wiring moves to commonMain; platform graphs supply
      engines, stores, sign-in, sharing, local files. iOS: IosGraph builds the shared AppGraph and runs `App()`.
- [ ] 7. iOS platform pieces: sign-in (WKWebView: YouTube Music cookie, Spotify sp_dc), local files (document
      picker + AVAsset metadata), sharing (UIActivityViewController), Wrapped export, Keychain secure store,
      NWPathMonitor network status.
- [ ] 8. iOS equalizer: AVPlayerItem audio tap (MTAudioProcessingTap) with the same 10-band biquad curve.
- [ ] 9. Distribution: an AltStore/SideStore source (apps.json) published with each release; README install
      steps; remove `hold-back-ios.yml`; release.
