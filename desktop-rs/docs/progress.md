# blossom desktop in Rust: progress

The task: rewrite the desktop app (Windows, Linux) in Rust under `desktop-rs/`, same look, motion and features as the
Compose app, under 80 MB of RAM in five states, first frame within 500 ms. Android and iOS stay as they are, and the
Kotlin desktop app stays as the reference. Work goes M0 to M7; **M0 is a gate: nothing else is ported before it passes.**

## Where it stands

**M0 has passed on Windows, as far as M0 can.** The glass matches Compose, and the user read about 60 MB for the installed
M0 scene in Task Manager on a real computer (Windows 11, i5-14600KF, RTX 3070 Ti), against a limit of 80 MB. The installed
app plays its track and animates FULL glass. The user reported one figure and not whether it was before or after scrolling.

Still unmeasured on real hardware: 30 minutes of playback, start-up time, frame times, 4K, and Linux with a GPU. State (c),
the full player with lyrics, doesn't exist before M5. About 20 MB are left for everything M0 doesn't have.

The first build froze on exit on that computer. The freeze matches one reproduced here: covers kept Skia's context alive
past the OpenGL context, and Skia waits in `while (glGetError() != 0)` for a driver that reports the missing context as an
error. `Gl` now releases everything first.

**The app itself is `crates/blossom`, installed as "blossom preview" beside the Kotlin app.** Version 0.5.5 has every
screen and feature of the Kotlin desktop app that could be found in its source, except what "Not in it" below names:

- **Library** (`crates/library`): the Kotlin app's SQLite format, everything as operations in a log. The first start copies
  the installed Kotlin app's database and appearance settings into the preview's own folder under a new device ID. The
  Kotlin app's files are only read.
- **Playback** (`blossom-audio`, `player`): gapless, crossfade, the ten-band equalizer, sleep timer, queue, autoplay.
- **Lyrics** (`crates/lyrics`, `shell/src/lyrics`): thirteen sources, word by word, beside the page, in the full player and
  over the whole window. The next song's are looked up while this one plays.
- **Media keys** (`crates/media`): MPRIS and the System Media Transport Controls.
- **Local files and saved songs** (encrypted in the Kotlin app's format), the storage page, the page without a connection.
- **Other sources and import**: SoundCloud, Untitled, Unreleased, playlists from Spotify and YouTube, sign-in with a cookie.
- **Discord, Last.fm, ListenBrainz, the update check** (`crates/integrations`).
- **Sync** over Google Drive, Dropbox, WebDAV or a folder, and pairing over the local network (`crates/sync`). A Gradle test
  (`DesktopRsInteropTest`) lets the Kotlin code and this one pair and sync with each other.
- **Wrapped, the welcome, licences, stats, all settings.**
- **Motion**: see `animations.md`. The frame budget monitor steps automatic glass down when frames take too long.
- **Screen readers** through accesskit: every control, list, slider and text field, and messages say themselves. Read here
  over AT-SPI; Narrator on Windows has not been tried.
- **Packages**: MSI and portable zip for Windows, AppImage and .deb for Linux, all made by the `desktop-rs` workflow. The
  .deb needs glibc 2.39 (Ubuntu 24.04 or newer).

Nothing is drawn while the window is minimised or wholly covered, and after ten seconds of that Skia's caches are emptied.

**The user read less than 25 MB at all times in Task Manager for 0.5.4, going up and down.** Before that 36 idle and 50 while
playing for 0.5.3, 45 and 80 for 0.5.2, 100 for 0.5.1, 140 to 180 for 0.5.0, 84 for 0.4.0, and 110 to 120 for 0.3.1. The aim is
now a steady figure below 10 MB. 0.5.5 has not been measured on a graphics card. See "Memory of the real app".

Not in it, or not tried:

- Songs in HLS with MPEG-TS parts, chained Ogg, and WebM's `DiscardPadding`.
- Google Drive, Dropbox, Last.fm and Discord need the app's own keys, which the workflow takes from the repository's
  secrets. Without them these rows are hidden or off, as in the Kotlin app.
- The update check is off in preview builds, because the releases on GitHub still hold the Kotlin app.
- It keeps its data in `blossom-preview` instead of `blossom` until it can take over completely.
- Narrow windows (MediumShell): the smallest window is wider than that.

Different from the Kotlin app on purpose:

- Sheets and dialogs lie over everything; the library's could end up partly under the player bar.
- A new song's lyrics open at the top. A crossfade keeps the loudness even at every sample instead of setting volumes every
  50 ms. After the sleep timer the volume is what it was before instead of 100 %.
- The local library shows one entry per song ID. HLS songs can be saved offline. Discord hears of changes once in 5 s.
- "Import Spotify Liked Songs" works. A press on Wrapped of more than half a second only pauses.
- Names of months and days are English; the Kotlin app takes the system's.
- `animations.md` has those of the motion.

YouTube is asked for a stream in two ways, InnerTubeX's and then NewPipe's, as in the Kotlin app (`sources/src/ytm/streams.rs`).
Both were given addresses in the container; fetching sound from them can't be tried there.

The equalizer makes everything about 12 dB quieter when it is on, because VLC's does, which the Kotlin app uses.

Errors go to `blossom.log` in the data folder. `BLOSSOM_DATA_DIR` sets another folder (nothing is copied into it unless
`BLOSSOM_IMPORT_DIR` names a Kotlin app's folder), `BLOSSOM_LOG=1` prints a line of state every second, and `BLOSSOM_SCRIPT`
names a file of steps the app goes through by itself (`crates/blossom/src/script.rs`). `BLOSSOM_DRAW` picks what draws: `angle`
(Direct3D 11, the default on Windows), `gl` (the driver's OpenGL) or `cpu`. `BLOSSOM_SILENT` plays without a sound card,
`BLOSSOM_TEST_STREAM` takes every song from one address, and `BLOSSOM_BLOCKS` tells heaps from other memory in reports and prints the sizes of their blocks.

Next step: the user's figure for 0.5.5, with `blossom.log` or the report of `measure.cmd`, which say what the memory is.

## Sound that stopped and covers that were missing (0.5.5)

- The user heard the sound stop for half a second in the middle of songs. What was found in the code: only 2 s were ready, and
  the thread that decodes also waited for the network. Now `ahead.rs` reads 1 to 4 MB ahead on its own thread and asks again when
  a connection breaks. A test serves a song with a delay of 2.6 s in the middle: silence before, none now. When Windows named
  another sound device, what was decoded was thrown away and read anew, with pauses of 500 ms; now the next device goes on with
  it. The thread that feeds Windows has the priority Windows gives to sound. Which of them the user heard isn't known:
  `blossom.log` now says when the sound was gone and for how long, and names slow servers and changes of device.
- Covers: the Skia that `skia-safe` offers ready-made for this set of features can't read WebP, so `image-webp` does. An answer
  that is no picture was kept on the disk as the cover for good. The signed addresses of untitled's covers expire; the page of the
  song is asked for a new one (tested against a stand-in, not the real site). Covers of local files are looked for in the app's
  own folder when the address kept with the song leads nowhere. The first failure of each cover goes to `blossom.log`.
- JPEG covers are read row by row, pixel for pixel the same: one 3000 pixels wide (and not progressive) no longer
  takes 36 MB for a moment.

## Memory of the real app

- **Memory that nothing has touched for two seconds goes back to Windows** (`crates/window/src/cold.rs`, Windows only). Above
  6 MB, a thread goes through the app's private pages all the time, a fiftieth every 40 ms, and has Windows take them
  out of the working set (`VirtualUnlock`). A page that is still needed comes back with its next use. Memory that is in use
  stays in RAM, and **the memory promised to the app (Task Manager's "commit size") doesn't shrink by this**. `BLOSSOM_KEEP=1`
  turns it off. Until 0.5.4 it took everything at once every five seconds, which made the figure go
  up and down. 0.5.4, measured with `scripts/probe-memory.ps1` on GitHub's Windows computer, 1280x800, in MB, 12 or more of
  it pictures that a graphics card holds itself:

  | | without | with |
  |---|---|---|
  | idle | 53 | 28 to 38 |
  | playing, song after song | 55 to 68 | 31 to 45 |
  | full player | 64 | 49 |
  | paused | 59 | 44 |

  The higher figures with it are from right after a report, which woke up all heaps. Reports no longer do.
  It doesn't slow drawing there: in turn on one computer, 84, 81 and 84 frames in 20 s without it and 83, 84 and 81 with it, at
  52 and 29 MB. Processor time was 23.9 s without and 24.5 s with it. At 60 frames a second or more this wasn't measured.
  0.5.5, the same way: 81, 80 and 81 frames without and 80, 79 and 85 with it, 24.2 and 24.3 s. Settled it stays between 26 and
  29 MB idle and between 29 and 31 paused, where 0.5.4 went from 25 to 33 and from 28 to 34.
- **No leak was found.** Four minutes on that computer (idle, playing, 24 skips, full player, paused): promised memory went from
  72 to 93 MB with the first song and the full player and stayed there. Here, 100 s idle, 100 s playing and 40 skips left the
  heap as it was. What went up on the user's computer isn't known; the log now also says how much is promised, for four hours.
- **0.5.3 against 0.5.2 on GitHub's Windows computer**, same steps, 1920x1080, silent sound, `scripts/probe-memory.ps1`, in MB.
  Of each figure about 29 (0.5.3) or 33 (0.5.2) idle are textures and the window's own pictures, which a graphics card holds itself.

  | | 0.5.2 | 0.5.3 |
  |---|---|---|
  | idle on Home | 85.9 | 63.2 |
  | playing | 103.2 | 69.9 |
  | full player | 112.8 | 77.8 |
  | back on Home, 5 s later | 131.0 | 90.0 |

  - The app makes Direct3D's device itself: without the driver's own threads, and with one frame waiting for the screen
    instead of three. With the next point this was 85.8 to 65.0 idle.
  - Five seconds after another song or page, Skia, ANGLE, the driver and all heaps let go of what they no longer need.
    Before, that happened once, twelve seconds after the start.
  - Windows' segment heap, asked for in the program's manifest: 63.2 instead of 64.5 idle, 69.9 instead of 74.2 playing.
  - Inter's four weights are read from the program itself instead of a copy (1.7 MB).
- **All that the app and its libraries hold while playing is 6.9 MB** (`heaptrack`, Linux, 0.5.3; 10 MB in 0.5.1), of which Rust's
  own is 2 to 3. The largest: 0.8 MB of sound ahead, 0.6 of SQLite. What is above that belongs to Windows and the driver.
- The device is made on a thread of its own while the window is. On that computer the page is laid out 94 ms after the start.
  The first frame came after 401 ms at 1280x800, nearly all of it drawing in software. **The very first start takes
  about a second there, over the limit of 500 ms**, because Windows compiles the shaders. Those can't be shipped: ANGLE
  ties them to the graphics card.
- The main thread needs about 2 ms per frame for the app (0.35) and Skia (1.6), at 1920x1080 while playing, in the container.
- **What is left is the driver's.** `heaptrack` on 0.5.1 while playing, software OpenGL: 138 MB live, of which 10 MB are the
  app's and Skia's own (the largest: 1.7 MB of fonts, 1.2 MB of covers on their way to the card, 0.8 MB of sound ahead).
  With 13 MB of textures, 100 MB on the user's card can't be explained by what the app asks for.
- **0.5.2 draws with OpenGL ES on Direct3D 11 through ANGLE on Windows** (`crates/window/src/angle.rs`), as Chrome and Avalonia
  do. The library is Avalonia's build from NuGet, fetched by `scripts/angle.ps1` with a pinned checksum, 5.4 MB. The aim is a
  smaller share for the driver. **That it is smaller on NVIDIA is an expectation, not a measurement.** If Direct3D fails to
  start, the driver's OpenGL draws, then the processor. Compiled shaders are kept in `shaders` in the data folder.
- GitHub's Windows computer has no graphics card, so textures count as the app's memory there, and none of this is a pass. The
  home page at 1280x800 took 78 and 83 MB with Direct3D and 127 with Mesa's OpenGL. At 1920x1080: 88 MB idle, 131 after
  1,000 covers. The M0 window looks the same with both (mean difference 0.017, limit 0.3, both drawn on that computer).
  **The very first start took 887 ms until the first frame, over the limit of 500**, because Windows compiles the shaders;
  starts after that took 261 and 278 ms with the kept ones.
- Direct3D loses its device when the driver is updated. The app then makes a new one and uploads its pictures again.
- Skia's own cache on the processor side may hold 1 MB instead of 256 when a graphics card draws.
- Found and fixed after 0.3.1: Skia's texture cache was full in every frame, so every frame made its textures anew,
  about 2,700 in 11 seconds; now about 72. Drivers keep freed textures for a while, so this may be a large part of the
  user's figure. **Its effect on a real graphics driver has not been measured.**
- **0.5.0 was a regression: 140 to 180 MB on the user's NVIDIA card.** What 0.4.0 and 0.5.0 ask of OpenGL was compared with
  `apitrace` on the same home page at 1920x1080. The same 33 programs, but 49.5 MB of textures instead of 30.8: the kept
  pictures of shadows and rims (10 MB) and the kept background (8 MB). Memory here grew by about as much (22 to 28 MB), the
  app's own part of it not at all. That this is the whole reason on the user's computer is likely, not proven.
- **0.5.1 has 13.0 MB of textures on the home page and 14 MB in the full player (0.5.0: 28).** Skia's cache holds 11 MB instead
  of 54, 39 at most while pages fade instead of 52. Memory here at rest: 175 MB PSS, against 209 for 0.5.0 and 182 for 0.4.0,
  most of it Mesa's. The main thread's time per frame is 2.7 times shorter than in 0.5.0 (4.8 ms against 12.8 in turn on a
  busy machine). How:
  - The background is one shader in one pass (`shaders/background.sksl`) instead of seven, and isn't kept.
  - Glass that shows only the background, which is all of it except the sidebar and the player bar, looks at that shader
    through the lens (`refraction_smooth.sksl`) without layers or a blur: blurring the background changes nothing but the
    grain, whose mean takes its place. The processor-only renderer still takes Compose's way.
  - The shadow is drawn straight away, the rim is kept with one byte per pixel, and panels have no layer of their own.
  - Pages that fade over each other use one layer, one after the other; what is unused goes after two seconds, not five.
  - On a graphics card the result is up to one or two steps of 255 away from Compose's in the background (mean 0.19 of 0.3
    allowed). All 245 scenes and the six OpenGL windows pass at the same threshold as before.
- In 0.4.0 Skia's cache settled at 34 to 37 MB at 1920x1080 with a limit of 64 MB.
- `heaptrack` on the real app, 32 seconds with a search and a song, 1920x1080, OpenGL in software: 137.5 MB of heap at the
  peak, of which **6.1 MB belong to the app and Skia together** and 131.4 MB to Mesa and X11. (A debug build, because only
  that plays a local file; the trace doesn't say when the peak was.) So "rewrite what isn't Rust" would not help: Skia,
  libopus and SQLite are part of those 6 MB. What counts is how much the graphics driver is asked for.
- After 0.4.0, on the home page at 1920x1080: the shadow and the rim of each glass panel were kept as pictures (the
  shadow no longer is), Skia is flushed twice instead of six times per frame and panel and no longer asks for errors. 1,830 OpenGL calls and 59 render
  passes per frame became 1,488 and 36, and the main thread's time went from 8.2 to 7.0 ms here (a quick measurement with
  software OpenGL). One HTTP client instead of two. **Not measured on a graphics card.**
- The log says how much memory there was at each step of the start ("with OpenGL", "after the first frame" and so on).
- `blossom.log` gets a `memory=` line after 20 s, 1, 5, 15 and 30 minutes that says what kind of memory it is.
- In 0.5.0 on Windows the app waits for the desktop's own clock instead of the driver's, if all screens have the same rate.
  The idea is that some drivers spin while they wait, which would show as processor time. **Not measured.**
- `scripts/measure-app.sh` and `measure-app.ps1` run the real app through all five states. Here, with software OpenGL, which
  doesn't count: 186, 207, 200 and 221 MB PSS for (a) to (d), nearly all Mesa's; first frame 205 to 238 ms warm.
- State (e) there in 0.5.0: 246 MB after 30 minutes, 38 more than in (b). 90 songs in a row and three minutes of one song
  add nothing, and after (d) the figure stays the same for over five minutes. The first visit to the full player adds about
  28 MB and scrolling 1,000 covers about 20: 18 MB of the first are compiled shaders and their code, 11 MB textures. These
  notes used to put that down to the software driver; the user's figure says that a real one keeps much of it as well.
- That script found a crash: a playlist's cover without room for its icon ended the app. Fixed, with a test.
- An idea if that isn't enough, unmeasured: fewer threads. Trimming the working set would lower the figure without needing less, so it isn't done.

## What M0 is

One borderless 1920x1080 window: the animated background, the floating sidebar and player bar with FULL glass, a
scrolling grid of 200 covers (1,000 with `--covers 1000`), and a streamed Opus track (WebM over HTTP ranges).

- `crates/blossom-ui`: background, glass, text, icons, colours. Shaders are backdrop 2.0.1's own, licence kept.
- `crates/blossom-audio`: range reader, demuxing (symphonia), Opus (libopus), output (cpal).
- `crates/m0`: the scene, the window app, and the tools `m0-fixtures`, `m0-server`, `m0-compare`, `m0-diff`.

## The crates

- `blossom-ui`: glass, text, colours, and the retained tree (`tree.rs`: layout, painting, pointer and keys, text input in
  `edit.rs`, scrollbars in `bars.rs`). A child's identity is its key, or its place if it has none.
- `shell`: the views, as functions of `model.rs`. `strings.rs` is generated from the Kotlin app's `strings.xml`.
- `library`: the database. `testdata/kotlin.db` was written by the Kotlin code (`DesktopRsFixtureTest`), and a test checks
  that both project the same operations to the same rows.
- `sources`: YouTube Music. `player`: the queue and what happens when a stream breaks. `blossom-audio`: one voice.
- `lyrics`, `integrations`, `sync`, `store` (saved songs, keys, preferences): as their names say.
- `media`: media keys and the system's player controls. `window`: the renderer and process code. `blossom`: `main.rs` is the window, `app.rs` what the app knows and does.

## Commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
scripts/compare.sh                    # Rust against the committed Compose references, writes results/
scripts/measure.sh --long --4k        # Linux: RAM, start-up, frame times
scripts/measure-app.sh                 # Linux: the real app in states (a) to (d); --long adds (e)
scripts/package-linux.sh out           # .deb, and AppImage if APPIMAGETOOL names appimagetool
scripts/try-app.sh target/fast/blossom  # searches, clicks a song, listens to what reaches the sound card
SERVER=target/debug/m0-server TRACK=crates/m0/data/loop.webm scripts/try-app.sh target/debug/blossom  # without YouTube
scripts/render-reference.sh           # re-renders reference/compose (Gradle, about 3 minutes)
scripts/render-window-reference.sh    # re-captures reference/compose-gl from a real Compose window
```

On Windows: `powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 -Long -FourK`. The `desktop-rs` workflow
attaches ready-made builds (`blossom-m0-windows-x64`, `blossom-m0-linux-x64`) with the scripts inside, so neither needs
a compiler; the Windows one needs the Visual C++ runtime, which hasn't been tried on a machine without it. `-Long` adds the 30 minutes of playback; without it the script takes about two minutes.

## Image comparison

A scene passes when at most 0.1 % of its pixels differ by more than 2.3 (CIEDE2000), the mean difference is at most 0.3,
and no 8x8 block averages above 2.3. The threshold was set before the first comparison and has not been changed.

- 245 scenes on the CPU, all passing: M0's, controls, ripples and long titles in motion, the lyrics, pages changing, the panel
  sliding, and the pages listed in `results/cpu/results.md`. Home, search, albums, artists, playlists, the full player and
  the sheets have no references; they were only looked at.
- Of M0's scenes on the CPU renderer on both sides, 30 of 30 pass, 22 are identical in every pixel (all 18 background frames, and the
  glass panels at FULL and REDUCED). `results/cpu/results.md`.
- Real OpenGL windows on both sides: 6 of 6 pass, worst mean 0.005. `results/gl/results.txt`. Both ran on Mesa's software
  driver; a hardware driver has not been compared.
- Windows (`windows-text` job, CPU renderer, Compose's references rendered on the same machine): 30 of 30 pass, and 5 of
  the 6 scenes with text are identical. These pictures are attached to the job, not committed.
- What is left on Linux is text: the dots of "i" and "l" differ slightly because Compose bundles its own FreeType and this
  app uses the system's. That is the "worst block" in every M0 scene.
- `m0-compare` stores a render and a difference map only for scenes that aren't identical; for the others the reference
  is the render.
- Comparing the OpenGL window with Compose's CPU pictures fails (worst block 7.8): Skia's GPU renderer draws the play
  button's thin rim differently from its CPU one. The Compose window does the same, which is why it has its own
  references.

## Playback

No real song has played yet anywhere it could be observed. `*.googlevideo.com`, where YouTube's audio comes from, is
closed to the container, and YouTube answers every song from a GitHub runner with "Sign in to confirm you're not a bot".

Everything after YouTube's answer has been run: `try-app.sh` with `TRACK` and `SERVER` plays a local WebM through the real
app into PulseAudio's null sink, and what arrives there is sound, not silence. Pausing and closing work as well.

- Through PulseAudio's ALSA plugin the position starts to move 1 to 2 seconds late, so pausing is heard late too: the
  plugin's default buffer is long. To be fixed by asking for a short one. Windows hasn't been measured.
- As in the Kotlin app, a clicked song keeps the keyboard, so Space right after the click starts it over.

## Measurements in the container

Linux, 4 cores, **no GPU: OpenGL is Mesa's llvmpipe, which renders on the CPU and keeps textures, framebuffers and
compiled shaders in the app's own memory. None of this counts as passing or failing.** Release build, 1920x1080, FULL.

| state | PSS MB | RSS MB | frame, p50 / p95 |
|---|---|---|---|
| (a) idle on Home | 147 | 179 | 43 / 56 ms |
| (b) playing | 151 | 185 | 45 / 55 ms |
| (d) after scrolling 1,000 covers, playing | 159 | 189 | 48 / 66 ms |
| (e) 30 minutes of playback, minute 1 / minute 30 | 151 / 151 | 184 / 185 | 45 / 59 ms |
| 4K at scale 2, after 1,000 covers | 251 | 305 | 300 / 341 ms |
| CPU renderer, standing still | 55 | 64 | |
| CPU renderer, background animating | 133 | | 149 ms |

- Nothing grows over 30 minutes: private memory went from 90.2 to 90.7 MB, 86 million audio frames without an underrun.
- `heaptrack` at the peak: 119 MB of heap, of which 110.8 MB is Mesa's and 8.5 MB ours.
- At 1080p the cover cache stays under its 8 MB limit (7.9 MB after 1,000 covers), Skia's GPU cache under 24 MB.
- HTTPS isn't exercised by M0 (its test server is plain HTTP). In a separate program the client, certificates and three
  real requests added 4.3 MB.
- The CPU renderer is no way out: at 149 ms a frame it cannot animate FULL glass.
- First frame: 308 to 333 ms with a cold disk cache, 217 to 270 ms warm. With an empty Mesa shader cache it was
  1,539 ms once; a real driver compiles shaders on first start too, so that needs measuring.
- Sound went to a null output. One device error was logged once, in a 4K run that kept all four cores busy; it did not
  come back in a repeat, and its kind wasn't recorded. The report now counts device underruns separately.
- At 4K the covers in view alone take 19 MB, more than the cache limit: what is on screen is never dropped.

On GitHub's Windows runner (also software OpenGL, no sound card) the script reported 124 to 141 MB of private working set
and a first frame of about 2.9 s. That shows the script works and nothing more. Sound on Windows has never been run.

## Decisions

- **OpenGL through glutin and Skia Ganesh**, as in the plan. Skia is m150, the version Compose 1.12.2 uses, which is what
  makes identical pixels possible.
- **skia-safe's features are fixed** to a set with published prebuilt binaries; building Skia needs hosts that aren't
  reachable here.
- `HighlightNode` in backdrop hands the rim light a wrapped shape, so its corner radius is always half the shorter side,
  not the panel's. Copied, because that is what users see.
- The Skia inside Compose smooths text on Windows with DirectWrite's gamma (1.8) instead of Skia's default. Every surface
  that shows text must be made with `text::surface_props()`; without it all text on Windows is slightly off.
- symphonia's WebM reader can't seek once it reached the end, so repeating reopens the demuxer.

## Left

- The five states on real computers, 4K, start-up time, and Linux with a graphics card.
- What "Not in it, or not tried" names, and taking over the Kotlin app's data folder.
