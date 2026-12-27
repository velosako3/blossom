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
click and play before anything else, so parts of M1, M3, M4 and M5 come first. It has the window (own title bar, moving,
resizing, double click, saved place), Home, Search with its four tabs and recent searches, album, playlist and artist
pages, the queue, the player bar, the keyboard shortcuts, and the colours of the cover. YouTube Music plays as a guest.

Not in it yet: Library, Stats, Settings, lyrics, the full player (their pages say they are on their way), likes, sign-in,
offline songs, sync, Discord, scrobbling, updates. Also missing in what is there: dragging songs around in the queue, the
fade between pages and of the error message, the sliding panel, narrow windows (MediumShell), the frame budget monitor,
screen readers, crossfade, gapless, the equalizer, and media keys. When YouTube refuses the VISIONOS client, there is no
second way (NewPipe's) yet.

It keeps its data in `blossom-preview` instead of `blossom` until M2 can take over the Kotlin app's data safely. Errors go
to `blossom.log` there. `BLOSSOM_DATA_DIR` sets another folder, `BLOSSOM_LOG=1` prints a line of state every second.

Next step: hear from the user whether it plays and how much memory it takes, then the full player with lyrics, M2, and
the rest of M1.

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
- `sources`: YouTube Music. `player`: the queue and what happens when a stream breaks. `blossom-audio`: one voice.
- `window`: the renderer and process code. `blossom`: `main.rs` is the window, `app.rs` what the app knows and does.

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

- With M1's controls there are 107 scenes on the CPU, all passing. The new screens have no references yet; they were only
  looked at.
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
- M1: in progress. M2 to M7: everything. `docs/animations.md` belongs to M1.
