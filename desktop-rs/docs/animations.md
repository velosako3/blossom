<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Every animation

What moves in the Compose desktop app, by which spec, and where that is in both apps. Kotlin paths leave out
`src/commonMain/kotlin/io/github/velosako3/blossom/`; Rust paths start at `crates/`. Line numbers are those of this commit.

`spring(d, s)` is Compose's spring with damping ratio `d` and stiffness `s`, `tween` runs in milliseconds with the easing
FastOutSlowIn (0.4, 0, 0.2, 1) unless another is named. "Token spring" is `blossomSpring()`: spring(0.8, 380). The maths of
both is `blossom-ui/src/motion.rs`, tested against values Compose wrote (`blossom-ui/tests/data/motion.txt`).

"Proof" names the scenes in `reference/compose` that are compared at fixed times (0, 50, 100, 150, 280 and 450 ms, and
where it takes longer, later ones). "Tests" means the values are tested but no pictures are compared.

## Everywhere

| what | spec | Kotlin | Rust | proof |
|---|---|---|---|---|
| Background drifts | 20 s loop, linear | `core/designsystem` `background/BlossomBackground.kt:51` | `blossom-ui/src/background.rs` `LOOP_MS` | `background_*` |
| Background takes the cover's colours | tween 600 | `BlossomBackground.kt:43-46` | `background.rs` `PALETTE_FADE` | tests |
| Controls shrink while pressed | token spring | `components/Press.kt:17` | `blossom-ui/src/tree.rs:532` | `control_press_*` |
| Ripple: grows in 225, its light comes in 75 and goes in 150 | Material 3 | Compose `RippleAnimation` | `blossom-ui/src/tree/ripple.rs` | `ripple_*` |
| Light under the pointer or the keyboard's focus | tween 15 or 45, linear | Compose `StateLayer` | `ripple.rs:76-80` | `ripple_hover`, `control_hover_*` |
| Slider's thumb, 12 to 18 dp | token spring | `components/GlassSlider.kt:60` | `tree.rs` `THUMB` | `control_drag_slider` |
| Switch | spring(0.9, 1400) | Material `FastSpatial` | `tree.rs` `SWITCH_SPRING` | tests |
| Entry of the sidebar | token spring, colour in Oklab | `components/GlassSidebar.kt:66` | `tree.rs:532` | `control_hover_item`, `control_click_item` |
| Sheet comes up, goes down | spring(0.85, 380), spring(1, 600) | `components/GlassSheet.kt:59-63` | `blossom-ui/src/components.rs:242` | tests |
| What is behind a sheet darkens | spring(1, 400) | `GlassSheet.kt:53` | `components.rs:237` | tests |
| Long titles scroll: rest 1.2 s, then 30 dp/s | linear | `feature/nowplaying` `MiniPlayer.kt:67`, `FullPlayer.kt:115` | `blossom-ui/src/tree/marquee.rs` | `marquee_*` |
| Mouse wheel | 6 dp at once, the rest at 1 dp per ms for up to 100 ms | Compose `MouseWheelScrollingLogic` | `blossom-ui/src/tree/input.rs` `turn`, `step_wheel` | tests |
| Progress ring and bar | Material's loops of 6,000 and 1,750 | Compose `ProgressIndicator` | `blossom-ui/src/tree/paint.rs` `spinner_at`, `loading_at` | tests |

## Shell

| what | spec | Kotlin | Rust | proof |
|---|---|---|---|---|
| One page takes another's place | in tween 280, out tween 150 | `composeApp` `navigation/BlossomNavHost.kt:73` | `shell/src/shell.rs`, `blossom/src/app.rs` `page.key(…)` | `window_page_*` |
| Queue or lyrics panel opens, closes | spring(1, 1500) | `composeApp` `shell/ExpandedShell.kt:117` | `shell/src/shell.rs` `PANEL_SPRING` | `window_panel_*` |
| Message about a song that can't be played | spring(1, 400) | `feature/nowplaying` `PlaybackErrorBanner.kt:44` | `shell/src/screens.rs` `error_banner` | tests |
| Lyrics in place of the cover | tween 280 | `FullPlayer.kt:99` | `shell/src/player.rs:83` | tests |
| Steps of the welcome | in tween 220 after 90, out tween 90 | `feature/settings` `onboarding/OnboardingFlow.kt:58` (`AnimatedContent`'s own) | `shell/src/welcome.rs:41` | tests |

## Lists

| what | spec | Kotlin | Rust | proof |
|---|---|---|---|---|
| A row dragged past others | spring(1, 400) | `feature/library` `PlaylistScreen.kt:162`, `feature/nowplaying` `QueueView.kt` (`ReorderableItem`) | `blossom-ui/src/tree/carry.rs:61` | tests |
| Rows close up, come and go | spring(1, 400) | the same, through `animateItem` | `blossom-ui/src/tree/layout.rs:207` | tests |
| A row pushed out to the side | tween 300 | `PlaylistScreen.kt:163` (`SwipeToDismissBox`) | `blossom-ui/src/tree/swipe.rs` `SETTLE` | tests |

## Lyrics

All in `feature/lyrics` `ui/panel/PlayerLyrics.kt` and `shell/src/lyrics/`. "Lyric easing" is cubic (0.41, 0, 0.12, 0.99).

| what | spec | Kotlin | Rust | proof |
|---|---|---|---|---|
| List follows the song | tween 350 to 500 by the time to the next line, lyric easing | `:1726` | `scroll.rs:127` | `lyrics_next` |
| The lines after it follow later, 6 % per line up to 3 | the same span, linear underneath | `:1985` | `lyrics.rs:230` | `lyrics_next` |
| A far jump | the list's own scroll, then tween 400, lyric easing | `:1737-1747` | `scroll.rs` | `lyrics_far`, `lyrics_back` |
| A line's blur and brightness by distance | tween 400, lyric easing | `:1850`, `:1858` | `rows.rs` `SETTLE` | `lyrics_next` |
| A line's size: 1, resting 0.98, pressed 0.96 | tween 400, pressed 120, lyric easing | `:1991` | `rows.rs:271` | `lyrics_next` |
| Light around the line that is sung | tween 420 | `:2006` | `rows.rs:272` | `lyrics_next` |
| Words light up, rise and swell | by the song's clock | `:2318-2373`, `providers/LyricLine.kt` | `voice.rs`, `lyrics/src/line.rs` | `lyrics_words` |
| What is left of a sung line dims | spring(1, 1500) | `:2320`, `:2344`, `:2373` | `rows.rs` `DEFAULT_SPRING` | `lyrics_next` |
| Answering voice opens, closes | tween 400 lyric easing, tween 450 after the scroll | `:2139` | `rows.rs:275-279` | `lyrics_duet`, tests |
| Pause: the row opens and closes, three dots fill | tween 400 and 350, lyric easing; dots by the clock | `:1893` | `rows.rs` | `lyrics_gap` |
| Bars while lyrics are looked up | 1.4 s loop, linear | `:1389` | `lyrics.rs` `SKELETON_PERIOD` | `lyrics_looking` |
| The clock glides after small corrections | 260 per 300 off, at most 2,000 | `LyricClock.kt:429-435` | `clock.rs` | tests |

## Wrapped

| what | spec | Kotlin | Rust | proof |
|---|---|---|---|---|
| Card takes the next one's place | in tween 260, out tween 200 | `feature/stats` `wrapped/WrappedScreen.kt:131` | `shell/src/wrapped.rs:524` | tests |
| Bar at the top | the card's time, linear | `WrappedScreen.kt:100` | `wrapped.rs` | `page_wrapped_story` |
| Numbers count up | tween 1,200 | `wrapped/WrappedCardView.kt:186` | `wrapped.rs:122` | tests |
| Covers pop in from 0.82 | spring(0.56, 228) | `WrappedCardView.kt:198` | `wrapped.rs:185` | tests |

## Reduce motion

The specs above become a jump, the background stands still at phase 0.18 and titles don't scroll. As in the Kotlin app, the
switch and the ripple keep moving.

## Different from Compose on purpose

- A row can be pushed aside after 4 dp instead of 0.125, or a click with a slightly shaky hand would move it.
- Rows of the queue are known by song and not by place, so they slide when one is removed; in the Kotlin app everything
  below the removed one fades instead.
- Tab scrolls a list at once instead of with a spring.

Not ported: `GlassNavBar.kt`, which only phones and narrow windows show, and the reveal of translated lines
(`PlayerLyrics.kt:2406`), which nothing in the desktop app gives any lines to.
