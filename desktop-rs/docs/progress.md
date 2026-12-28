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

**The app itself exists since then: `crates/blossom`, installed as "blossom preview".** The user asked for something to
click and play before anything else, so parts of M1 to M5 come first. It has the window (own title bar, moving, resizing,
double click, saved place), Home, Search, album, playlist and artist pages, the queue with dragging, the player bar, the
keyboard shortcuts and the colours of the cover. YouTube Music plays as a guest. Since 0.4.0 also:

- The library in the Kotlin app's SQLite format (`crates/library`): playlists, likes, plays, synced settings, all as
  operations in a log, like there. The first start copies the installed Kotlin app's database and appearance settings
  into the preview's own folder, under a new device ID. The Kotlin app's files are only read.
- Library page (playlists with search, sort, grid, folders, pins, menus; Liked Songs), playlist page (typing a name and
  description, dragging, multi-select, removing), the sheets and dialogs, playlists in the sidebar, the heart.
- The full player. Its menu is where songs are added to playlists, as in the Kotlin app.
- Lyrics after 0.4.0: thirteen sources with their formats and timing (`crates/lyrics`), the panel that sings along word
  by word (`shell/src/lyrics`) beside the page, beside or instead of the cover, and over the whole window; saved in the
  library. 45 scenes are compared with Compose, all pass. Of the sources only YouTube Music could be asked from the
  container; the CI job `play` prints what each one answers. Differences: a new song's lyrics open at the top.
- Sound after 0.4.0: songs follow each other without a gap (if both have the same sample rate), crossfade, the ten-band
  equalizer with its page, and the sleep timer. The equalizer is a port of VLC's (`blossom-audio/src/equalizer.rs`), which
  the Kotlin app uses, so it also makes everything about 12 dB quieter when it is on. Differences, on purpose: a
  crossfade keeps the loudness even at every sample instead of setting volumes every 50 ms, and after the sleep timer
  the volume is what it was before instead of 100 %. Heard through PulseAudio in the container; not on a real sound card.
- Media keys and the system's player controls (`crates/media`): MPRIS on Linux, tried with `gdbus` against the running
  app; the System Media Transport Controls on Windows, where a test asks Windows what it shows and presses pause.
- Settings: theme (also following the system), glass, reduced motion, the system's title bar, autoplay, about. Only what
  does something is shown; the other rows come with what they set. The hint under "Glass effects" says Auto steps down
  when the device can't keep up; that needs the frame budget monitor, which is missing, so Auto is FULL.
- Stats: week, month and year, without Wrapped. Names of months and days are English; the Kotlin app takes the system's.
- What was listened to is recorded for them, also after a crash (`library/src/plays.rs`).

**The real app is just over the limit of 80 MB: the user read 84 MB and 1.5 % of the processor in Task Manager for 0.4.0**
(0.3.1 had 110 idle and 120 playing). See "Memory of the real app".

Not in it yet: Wrapped, the rest of Settings, Local files, Saved, Import, Unreleased (their pages say they are on their way),
sign-in, offline songs, sync, Discord, scrobbling, updates. Also missing in what is there: the fade between pages and of
the error message, the sliding panel, swiping playlist rows away, long titles that scroll in the full player, narrow
windows (MediumShell), the frame budget monitor, and screen readers. When
YouTube refuses the VISIONOS client, there is no second way (NewPipe's) yet.

One deliberate difference: sheets and dialogs lie over everything. In the Kotlin app those of the library are part of
the page and can end up partly under the player bar.

It keeps its data in `blossom-preview` instead of `blossom` until it can take over completely. Errors go to `blossom.log`
there. `BLOSSOM_DATA_DIR` sets another folder (nothing is copied into it unless `BLOSSOM_IMPORT_DIR` names a Kotlin
app's folder), `BLOSSOM_LOG=1` prints a line of state every second.

Next step: local files and offline songs. The user's `memory=` log lines are still wanted.

## Memory of the real app

- Found and fixed after 0.3.1: Skia's texture cache was full in every frame, so every frame made its textures anew,
  about 2,700 in 11 seconds; now about 72. Drivers keep freed textures for a while, so this may be a large part of the
  user's figure. **Its effect on a real graphics driver has not been measured.**
- Skia's cache now settles at 34 to 37 MB at 1920x1080 with a limit of 64 MB; on a graphics card most of that is video memory.
- `heaptrack` on the real app, 32 seconds with a search and a song, 1920x1080, OpenGL in software: 137.5 MB of heap at the
  peak, of which **6.1 MB belong to the app and Skia together** and 131.4 MB to Mesa and X11. (A debug build, because only
  that plays a local file; the trace doesn't say when the peak was.) So "rewrite what isn't Rust" would not help: Skia,
  libopus and SQLite are part of those 6 MB. What counts is how much the graphics driver is asked for.
- After 0.4.0, on the home page at 1920x1080: the shadow and the rim of each glass panel are kept as pictures, Skia is
  flushed twice instead of six times per frame and panel and no longer asks for errors. 1,830 OpenGL calls and 59 render
  passes per frame became 1,488 and 36, and the main thread's time went from 8.2 to 7.0 ms here (a quick measurement with
  software OpenGL). One HTTP client instead of two. **Not measured on a graphics card.**
- The log says how much memory there was at each step of the start ("with OpenGL", "after the first frame" and so on).
- `blossom.log` gets a `memory=` line after 20 s, 1, 5, 15 and 30 minutes that says what kind of memory it is.
- Ideas if that isn't enough, unmeasured: Direct3D instead of OpenGL, storing Skia's compiled programs (33 are compiled at
  every start), fewer threads. Trimming the working set would lower the figure without needing less, so it isn't done.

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
- `media`: media keys and the system's player controls. `window`: the renderer and process code. `blossom`: `main.rs` is the window, `app.rs` what the app knows and does.

## Commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
scripts/compare.sh                    # Rust against the committed Compose references, writes results/
scripts/measure.sh --long --4k        # Linux: RAM, start-up, frame times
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

- 155 scenes on the CPU, all passing: M0's, the controls in motion, the lyrics, Material's slider and the equalizer page.
  The other new screens have no references yet; they were only looked at.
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

- M0: the remaining measurements on real computers, listed at the top. State (c), the full player
  with word-by-word lyrics, can only be measured once it exists (M5).
- M1, M2, M3 and M5: in progress. M4 beyond YouTube Music, M6, most of M7: everything. `docs/animations.md` belongs to M1.
