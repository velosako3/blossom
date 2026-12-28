// SPDX-License-Identifier: AGPL-3.0-or-later
//! `m0-compare COMPOSE_DIR COVERS_DIR OUT_DIR [--without-text]`: renders every reference scene and compares it with
//! Compose's picture. The references were made on Linux; `--without-text` leaves out the scenes with text, which every
//! system rasterises its own way.
//! Writes `results.md` and, for scenes that aren't identical, the render and a difference map; exits with 1 if a scene fails or is missing.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use blossom_m0::compare::{Difference, MAX_BLOCK_MEAN, MAX_MEAN, MAX_NOTICEABLE_SHARE, NOTICEABLE, Pixels, compare};
use blossom_m0::covers;
use blossom_m0::scene::{CARD, Look, Scene};
use blossom_lyrics::{LyricAlignment, LyricLine, LyricWord};
use blossom_offline::{self as offline, Saved, State};
use blossom_player::{EqSettings, Preset};
use blossom_shell::lyrics::{Lyrics, LyricsPanel};
use blossom_shell::lyrics::clock::Reading;
use blossom_shell::model::{self, Account, Accounts, Destination, GlassPreference, Here, Load, Message, Page, Panel, Repeat, Settings, SignIn, Stats, ThemeMode};
use blossom_shell::strings::app as strings;
use blossom_library::Entry;
use blossom_library::import::{Failure, Job, Stage, Target};
use blossom_library::op::{EntryStatus, PlayEvent};
use blossom_library::stats::{Period, PeriodKind, artist_key, compute};
use blossom_library::wrapped::{Card, deck};
use blossom_shell::stats::stats as shown_stats;
use blossom_shell::wrapped::{self, Clock, Moving, Story};
use jiff::civil::date;
use jiff::tz::TimeZone;
use blossom_shell::import::{self as importing, Import, State as Importing};
use blossom_shell::unreleased::{self, Artists, Catalog, Options, Shown};
use blossom_shell::sync::{self, Code, Pair, Status, Syncing};
use blossom_shell::shell::{PANEL_SPRING, RIGHT_PANEL, Side, Sidebar, shell};
use blossom_shell::{library, screens, settings, welcome};
use blossom_sources::links::{Kind as LinkKind, Link, Service};
use blossom_sources::trackers::{self, ArtistCatalog, Era, TrackerSong};
use blossom_sources::{AlbumRef, ArtistRef, SourceKind, Track, TrackId};
use blossom_sync::pairing::Payload;
use blossom_sync::{BackendConfig, BackendKind, Row};
use blossom_ui::background::{Background, STILL_PHASE, phase_at};
use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, button, chip, material_slider, media_card, media_row, sidebar_item, slider};
use blossom_ui::glass::{Behind, Glass, Quality, tint_alpha};
use blossom_ui::text::{TITLE_MEDIUM, surface_props};
use blossom_ui::icons;
use blossom_ui::motion::{Animated, Easing, FAST_MS, STANDARD_MS, Spec};
use blossom_ui::theme::{DARK, DEFAULT_PALETTE, LIGHT, RADIUS_FULL, RADIUS_LARGE};
use blossom_ui::tree::{Theme, Tree, Wheel};
use blossom_ui::view::{Kind, Overlay, View, column, row, text};
use skia_safe::{Canvas, Data, EncodedImageFormat, Image, ImageInfo, Paint, PaintStyle, Point, Rect, surfaces};

const QUALITIES: [(Quality, &str); 3] = [(Quality::Off, "off"), (Quality::Reduced, "reduced"), (Quality::Full, "full")];

/// The variants the Kotlin test renders: quality, dark, scroll positions.
const M0_SCENES: [(Quality, bool, &[i32]); 4] =
    [(Quality::Full, true, &[0, 130, 1_777]), (Quality::Full, false, &[130]), (Quality::Reduced, true, &[130]), (Quality::Off, true, &[130])];

fn theme(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

fn render(size: (i32, i32), draw: impl FnOnce(&Canvas)) -> Image {
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul(size, None), None, Some(&surface_props())).expect("surface");
    draw(surface.canvas());
    surface.image_snapshot()
}

/// The stripes, discs and white bar of the Kotlin test's `BusyShapes`.
fn busy_shapes(canvas: &Canvas, (w, h): (f32, f32)) {
    let hues = [0xFFE53935, 0xFFFFB300, 0xFF43A047, 0xFF1E88E5, 0xFF8E24AA].map(Rgba::argb);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(Rgba::argb(0xFF14121C).skia());
    canvas.draw_rect(Rect::from_wh(w, h), &paint);
    paint.set_style(PaintStyle::Stroke).set_stroke_width(18.0);
    let mut x = -h;
    let mut i = 0;
    while x < w {
        paint.set_color(hues[i % 5].with_alpha(0.55).skia());
        canvas.draw_line(Point::new(x, h), Point::new(x + h, 0.0), &paint);
        x += 36.0;
        i += 1;
    }
    paint.set_style(PaintStyle::Fill);
    for k in 0..9usize {
        let third = (k % 3) as f32;
        paint.set_color(hues[k % 5].skia());
        canvas.draw_circle((90.0 + k as f32 * 120.0, 160.0 + 220.0 * third), 70.0 + 18.0 * third, &paint);
    }
    paint.set_color(Rgba::WHITE.skia());
    canvas.draw_rect(Rect::from_xywh(w * 0.62, h * 0.12, 28.0, h * 0.76), &paint);
}

fn glass_scene(quality: Quality, dark: bool) -> Image {
    let colors = if dark { DARK } else { LIGHT };
    let tint = colors.surface.with_alpha(tint_alpha(quality, dark, colors.surface, colors.on_surface, DEFAULT_PALETTE.dominant));
    let size = (900.0, 640.0);
    render((900, 640), |canvas| {
        busy_shapes(canvas, size);
        for (x, y, w, h, radius) in [
            (60.0, 50.0, 560.0, 340.0, RADIUS_LARGE),
            (60.0, 430.0, 300.0, 60.0, RADIUS_FULL),
            (420.0, 430.0, 88.0, 88.0, RADIUS_FULL),
            (660.0, 40.0, 200.0, 560.0, RADIUS_LARGE),
            (60.0, 540.0, 44.0, 44.0, RADIUS_FULL),
        ] {
            canvas.save();
            canvas.translate((x, y));
            Glass::new((w, h), radius, false, 1.0, quality, tint).draw(canvas, (x, y), Behind::Any(&|c| busy_shapes(c, size)), &|_| {});
            canvas.restore();
        }
    })
}

/// What the pointer does before the frames of a scene, as in the Kotlin test's `controls`.
enum Step {
    Move(f32, f32),
    Press,
    Release,
}

/// Milliseconds after the steps, and the frames Compose drew by then.
const MOMENTS: [(u32, i64); 7] = [(0, 0), (16, 1), (50, 4), (100, 7), (150, 10), (280, 18), (450, 29)];
const FRAME_NANOS: i64 = 16_000_000;

/// The Kotlin test's `Controls`.
struct Gallery {
    item: usize,
    value: f32,
}

#[derive(Clone)]
enum Used {
    Nothing,
    Item(usize),
    Value(f32),
}

impl Gallery {
    fn view(&self) -> View<Used> {
        let colors = DARK;
        let at = |x: f32, y: f32, view: View<Used>| view.overlay(Overlay { left: Some(x), top: Some(y), ..Default::default() });
        let item = |i: usize, label: &'static str| sidebar_item(label, Some(icons::MUSIC_NOTE), self.item == i, &colors, Used::Item(i));
        row(vec![
            at(30.0, 30.0, IconButton::new(icons::PLAY_ARROW, "Play", colors.on_surface, Used::Nothing).view()),
            at(100.0, 30.0, button("Import playlist", None, false, true, &colors, Used::Nothing)),
            at(260.0, 30.0, button("Play all", None, true, true, &colors, Used::Nothing)),
            at(390.0, 34.0, chip("Artists", None, false, &colors, Used::Nothing)),
            at(500.0, 34.0, chip("Songs", None, true, &colors, Used::Nothing)),
            at(30.0, 100.0, column(vec![item(0, "Home"), item(1, "Library")]).width(200.0)),
            at(300.0, 112.0, column(vec![slider("", self.value, Used::Value, None)]).width(300.0)),
            at(260.0, 170.0, column(vec![media_row("Pink + White".into(), Some("Frank Ocean".into()), None, Some("3:04".into()), vec![], &colors, Used::Nothing)]).width(350.0)),
            at(30.0, 220.0, media_card("A title long enough for two lines".into(), Some("Frank Ocean".into()), None, false, CARD, &colors, Used::Nothing)),
        ])
        .fill()
    }

    fn update(&mut self, tree: &mut Tree<Used>) {
        for message in tree.take_messages() {
            match message {
                Used::Nothing => continue,
                Used::Item(i) => self.item = i,
                Used::Value(v) => self.value = v,
            }
            tree.show(self.view());
        }
    }
}

fn check_controls(report: &mut Report) {
    use Step::{Move, Press, Release};
    let scenes: [(&str, &[Step]); 11] = [
        ("press_icon", &[Move(52.0, 52.0), Press]),
        ("press_button", &[Move(170.0, 52.0), Press]),
        ("press_prominent", &[Move(300.0, 52.0), Press]),
        ("press_chip", &[Move(430.0, 52.0), Press]),
        ("press_chosen_chip", &[Move(540.0, 52.0), Press]),
        ("hover_item", &[Move(100.0, 170.0)]),
        ("click_item", &[Move(100.0, 170.0), Press, Release]),
        ("drag_slider", &[Move(400.0, 128.0), Press, Move(480.0, 128.0)]),
        ("hover_row", &[Move(400.0, 200.0)]),
        ("press_row", &[Move(400.0, 200.0), Press]),
        ("press_card", &[Move(100.0, 300.0), Press]),
    ];
    let size = (640.0, 460.0);
    for (name, steps) in scenes {
        let mut gallery = Gallery { item: 0, value: 0.3 };
        let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Full, reduce_motion: false, scale: 1.0 };
        let mut tree = Tree::new(theme, size);
        tree.show(gallery.view());
        tree.frame(0);
        // What the pointer did shows from the next frame on; at 0 ms the window still has the last one.
        let mut check = |tree: &Tree<Used>, ms| {
            let image = render((640, 460), |c| tree.draw_over(c, &|c| busy_shapes(c, size), &|_, _| None));
            report.check(&format!("control_{name}_{ms}ms"), &image);
        };
        check(&tree, 0);
        for step in steps {
            match step {
                Move(x, y) => tree.pointer_moved(*x, *y),
                Press => tree.pointer_down(),
                Release => tree.pointer_up(),
            }
            gallery.update(&mut tree);
        }
        let mut frame = 0;
        for (ms, frames) in &MOMENTS[1..] {
            while frame < *frames {
                frame += 1;
                tree.frame(frame * FRAME_NANOS);
            }
            check(&tree, *ms);
        }
    }
}

/// The Kotlin test's `ripples`.
fn check_ripples(report: &mut Report) {
    let size = (460.0, 160.0);
    let at = |x: f32, y: f32, view: View<()>| view.overlay(Overlay { left: Some(x), top: Some(y), ..Default::default() });
    let start = || {
        let line = row(vec![text("Clear saved lyrics", TITLE_MEDIUM, DARK.on_surface)]).size(400.0, 56.0).padding(20.0, 14.0);
        let long = text("Everything In Its Right Place (Live in Oxford)", TITLE_MEDIUM, DARK.on_surface).marquee();
        let mut tree = Tree::new(Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Full, reduce_motion: false, scale: 1.0 }, size);
        tree.show(row(vec![at(30.0, 30.0, line.ripple(DARK.on_surface).on_click(())), at(30.0, 110.0, column(vec![long]).width(200.0))]).fill());
        tree.frame(0);
        tree
    };
    let mut check = |tree: &Tree<()>, name: String| report.check(&name, &render((460, 160), |c| tree.draw_over(c, &|c| busy_shapes(c, size), &|_, _| None)));
    for name in ["hover", "press", "click"] {
        let mut tree = start();
        tree.pointer_moved(100.0, 60.0);
        let mut frame = 0;
        if name != "hover" {
            (1..=3).for_each(|frame| _ = tree.frame(frame * FRAME_NANOS));
            frame = 3;
            tree.pointer_down();
        }
        let start = frame;
        if name == "click" {
            tree.pointer_up();
        }
        for (ms, frames) in &MOMENTS[1..] {
            while frame < start + *frames {
                frame += 1;
                tree.frame(frame * FRAME_NANOS);
            }
            check(&tree, format!("ripple_{name}_{ms}ms"));
        }
    }
    let mut tree = start();
    let mut frame = 0;
    for (seconds, frames) in [(1, 62), (3, 188), (9, 563), (14, 875), (48, 3_000)] {
        while frame < frames {
            frame += 1;
            // Compose needs a frame to find out that the text is too long.
            tree.frame((frame - 1) * FRAME_NANOS);
        }
        check(&tree, format!("marquee_{seconds}s"));
    }
}

/// The Kotlin test's `window`.
fn check_window(report: &mut Report) {
    let size = (1_000.0, 640.0);
    let track = model::Track { id: "ytm:m0".into(), title: "Pink + White".into(), artists: "Frank Ocean".into(), cover: None, duration_ms: 184_000 };
    let playback = model::Playback { track: Some(track), playing: true, shuffle: true, repeat: Repeat::All, position_ms: 61_000, duration_ms: 184_000, liked: Some(false), ..Default::default() };
    let view = |page: Page, panel: Option<Panel>, width: f32| {
        let content = row(vec![text("A page", TITLE_MEDIUM, DARK.on_surface)]).padding(20.0, 20.0).fill_width().glass(RADIUS_LARGE, false);
        let content = column(vec![content.height(if page == Page::Home { 100.0 } else { 300.0 })]);
        let tween = |ms| Spec::Tween { ms, easing: Easing::FAST_OUT_SLOW_IN };
        let content = content.key(page as u64).replaces(tween(STANDARD_MS), tween(FAST_MS));
        let queue = if panel.is_some() { text("Nothing queued.", TITLE_MEDIUM, DARK.on_surface) } else { column(vec![]) };
        let side = (width > 0.0 || panel.is_some()).then_some(Side { panel, content: queue, width });
        shell(&Sidebar { page, playlists: None, version: 0, current: &Destination::Top(page) }, content, side, &playback, &DARK)
    };
    let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Full, reduce_motion: false, scale: 1.0 };
    for (name, page, from, to) in [("panel_opens", Page::Home, 0.0, RIGHT_PANEL), ("panel_closes", Page::Home, RIGHT_PANEL, 0.0), ("page", Page::Search, 0.0, 0.0)] {
        let panel = |width: f32| (width > 0.0).then_some(Panel::Queue);
        let mut tree = Tree::new(theme, size);
        tree.show(view(Page::Home, panel(from), from));
        tree.frame(0);
        let mut width = Animated::new(from);
        let mut frame = 0;
        for (ms, frames) in &MOMENTS[1..] {
            while frame < *frames {
                frame += 1;
                width.frame(frame * FRAME_NANOS);
                width.animate_to(to, PANEL_SPRING);
                tree.show(view(page, panel(to), width.value()));
                tree.frame(frame * FRAME_NANOS);
            }
            report.check(&format!("window_{name}_{ms}ms"), &render((1_000, 640), |c| tree.draw_over(c, &|c| busy_shapes(c, size), &|_, _| None)));
        }
    }
}

/// The Kotlin test's `sliders`.
fn check_sliders(report: &mut Report) {
    for dark in [true, false] {
        let colors = if dark { DARK } else { LIGHT };
        let slider = |value: f32, steps| material_slider("", value, steps, |_| ());
        let mut rows: Vec<View<()>> = [0.0, 5.0, 12.0].map(|value| slider(value / 12.0, 11)).into();
        rows.extend([-12.0, -3.5, 12.0].map(|db: f32| slider((db + 12.0) / 24.0, 0)));
        rows.push(slider(0.75, 0).enabled(false));
        let theme_ = Theme { colors, palette: DEFAULT_PALETTE, quality: Quality::Full, reduce_motion: true, scale: 1.0 };
        let mut tree = Tree::new(theme_, (400.0, 420.0));
        tree.show(column(rows).fill().padding(20.0, 20.0));
        tree.frame(0);
        tree.pointer_moved(60.0, 92.0);
        tree.pointer_down();
        tree.pointer_moved(90.0, 92.0);
        tree.frame(FRAME_NANOS);
        let image = render((400, 420), |c| tree.draw_over(c, &|c| _ = c.clear(colors.background.skia()), &|_, _| None));
        report.check(&format!("sliders_{}", theme(dark)), &image);
    }
}

/// The Kotlin test's `pages`.
fn check_page(report: &mut Report, name: &str, (w, h): (i32, i32), view: View<Message>) {
    let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Full, reduce_motion: true, scale: 1.0 };
    let size = (w as f32, h as f32);
    let mut tree = Tree::new(theme, size);
    tree.show(view);
    tree.frame(0);
    if name.starts_with("wrapped") {
        // What pops in is there with the second frame.
        tree.frame(1);
        tree.frame(1_000_000_000);
    }
    if name.ends_with("scrolled") {
        tree.pointer_moved(300.0, 400.0);
        tree.wheel(Wheel::Notches(-1.0));
        (1..120i64).for_each(|frame| _ = tree.frame(frame * FRAME_NANOS));
        tree.pointer_left();
        // Whatever faded in under the pointer fades out again.
        (120..240i64).for_each(|frame| _ = tree.frame(frame * FRAME_NANOS));
    }
    let image = render((w, h), |c| tree.draw_over(c, &|c| busy_shapes(c, size), &|_, _| None));
    report.check(&format!("page_{name}"), &image);
}

fn check_pages(report: &mut Report) {
    let mut check = |name: &str, size: (i32, i32), view: View<Message>| check_page(report, name, size, view);
    let rock = EqSettings { enabled: true, preamp: -3.5, ..EqSettings::default() }.choose(Preset::Rock);
    check("equalizer", (700, 1000), settings::equalizer(&rock, 0, &DARK));
    let songs: std::sync::Arc<[Track]> = (0..4)
        .map(|i| Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("s{i}")),
            title: format!("Song number {i}"),
            artists: vec![ArtistRef::named(format!("Artist {i}"))],
            album: Some(AlbumRef { id: None, title: format!("Album {i}") }),
            duration_ms: if i == 2 { 0 } else { 61_000 * (i + 1) },
            artwork_url: None,
            explicit: false,
        })
        .collect();
    let folders = Here { local: songs.clone(), folders: ["/home/me/Music", "/media/disk/More"].map(Rc::from).into(), ..Here::default() };
    check("local_files", (760, 700), library::local_files(&folders, 0, &DARK));
    check("local_files_none", (760, 300), library::local_files(&Here::default(), 0, &DARK));
    let kept = [0, 2, 3].map(|i: usize| (songs[i].id.clone(), if i == 3 { State::Queued } else { State::Saved })).into();
    let here = Here { online: false, saved: Rc::new(Saved { states: kept, ..Saved::default() }), ..Here::default() };
    check("liked", (760, 500), library::songs_of(&songs, &here, "", 0, &DARK));
    check("saved_none", (760, 200), library::songs_of(&[].into(), &here, strings::SAVED_EMPTY, 0, &DARK));
    let limited = offline::Settings { wifi_only: true, limit_bytes: Some(5_000_000_000), ..offline::Settings::default() };
    check("storage", (760, 760), settings::storage(340_000_000, &limited, 0, &DARK));
    check("storage_none", (760, 760), settings::storage(0, &offline::Settings::default(), 0, &DARK));
    check("notices", (760, 300), column(vec![screens::notices(true, true, &DARK).expect("both")]).fill());
}

/// `morePages` of the Kotlin test.
/// The cards of a Wrapped, its screen at the end of the story, the stats they come from, and the banner on Home.
fn check_wrapped(report: &mut Report) {
    let london = TimeZone::get("Europe/London").expect("a time zone");
    let songs = [
        ("Pink + White", "Frank Ocean", "Blonde"),
        ("Snooze", "SZA", "SOS"),
        ("Alright", "Kendrick Lamar", "To Pimp a Butterfly"),
        ("See You Again", "Tyler, The Creator", "Flower Boy"),
        ("Bad Habit", "Steve Lacy", "Gemini Rights"),
        ("Cranes in the Sky", "Solange", "A Seat at the Table"),
    ];
    let song = |i: usize| Track {
        id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{i}")),
        title: songs[i].0.into(),
        artists: vec![ArtistRef::named(songs[i].1)],
        album: Some(AlbumRef { id: None, title: songs[i].2.into() }),
        duration_ms: 210_000,
        artwork_url: None,
        explicit: false,
    };
    let ms = |year, month, day, hour, minute| date(year, month, day).at(hour, minute, 0, 0).to_zoned_datetime(london.clone()).expect("a time").timestamp().as_millisecond();
    let play = |n: usize| PlayEvent {
        id: format!("p{n}"),
        track: song((n * n) % 6),
        started_at: ms(2026, 11, 16 + (n % 7) as i8, [8, 13, 18, 21, 22, 23, 23][n % 7], (n % 60) as i8),
        played_ms: 200_000,
        counted: !n.is_multiple_of(7),
        device_id: "d".into(),
    };
    let plays: Vec<_> = (0..80).map(play).collect();
    let period = Period::containing(PeriodKind::Week, plays[0].started_at, london.clone());
    let firsts = [(artist_key(&ArtistRef::named("Frank Ocean")), ms(2025, 3, 1, 0, 0))].into();
    let stats = compute(&period, &plays, &firsts, 140 * 60_000);
    let deck = deck(&period, Some(&stats));
    let palette = Rc::new(Cell::new(DEFAULT_PALETTE));
    let card = |card: &Card, width| wrapped::card(card, width, DEFAULT_PALETTE, &Moving::new(palette.clone()), &DARK);
    for (i, one) in deck.iter().chain([&Card::NotEnoughData]).enumerate() {
        check_page(report, &format!("wrapped_{i:02}"), (360, 640), card(one, 360.0));
    }
    check_page(report, "wrapped_large", (600, 1067), card(&deck[2], 600.0));
    let mut story = Story::new(deck.into(), -10_000_000_000);
    story.clock.borrow_mut().pause(true, 0);
    story.go(11, 0);
    *story.clock.borrow_mut() = Clock::start(-10_000_000_000);
    check_page(report, "wrapped_story", (760, 700), wrapped::screen(&story, (760.0, 700.0), Some(true), &DARK));
    let page = |stats| Stats { kind: PeriodKind::Week, label: period.label().into(), has_next: false, stats, wrapped: wrapped::open(&period) };
    check_page(report, "stats", (760, 2100), shown_stats(&page(Some(Rc::new(stats))), 0, &DARK));
    check_page(report, "stats_none", (760, 500), shown_stats(&Stats { has_next: true, ..page(None) }, 0, &DARK));
    let november = Period::containing(PeriodKind::Month, plays[0].started_at, london);
    check_page(report, "wrapped_banner", (760, 120), wrapped::banner(&november, &DARK));
}

fn check_more_pages(report: &mut Report) {
    let mut check = |name: &str, (w, h): (i32, i32), view: View<Message>| check_page(report, name, (w, h), view);
    let link = Link { service: Service::Spotify, kind: LinkKind::Playlist, url: "https://open.spotify.com/playlist/x".into() };
    let entry = |i: i32, title: &str, artist: &str, status: EntryStatus| Entry {
        id: format!("e{i}"),
        track: (status != EntryStatus::Unavailable).then(|| Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{i}")),
            title: title.into(),
            artists: vec![ArtistRef::named(artist)],
            album: None,
            duration_ms: 200_000,
            artwork_url: None,
            explicit: false,
        }),
        status,
        source_title: title.into(),
        source_artist: artist.into(),
        confidence: None,
        added_at: 0,
    };
    let entries = [("Blinding Lights", "The Weeknd", EntryStatus::Matched), ("Heat Waves", "Glass Animals", EntryStatus::Uncertain), ("Unreleased Demo", "Some Artist", EntryStatus::Unavailable)];
    let entries: Vec<Entry> = entries.into_iter().zip(1..).map(|((title, artist, status), i)| entry(i, title, artist, status)).collect();
    let job = |stage, total, done, attention| Job {
        id: "j".into(),
        url: link.url.clone(),
        service: link.service,
        target: Target::New { name: None },
        playlist: Some("p".into()),
        stage,
        created_at: 0,
        total: Some(total),
        done,
        attention,
    };
    let mut page = |name: &str, height, state, typed: &str, entries: &[Entry]| {
        let clipboard = (name == "idle").then(|| link.clone());
        let page = Import { state, text: typed.into(), name: "".into(), clipboard, has_playlists: true, entries: entries.into() };
        check(&format!("import_{name}"), (760, height), importing::import(&page, 0, &DARK));
    };
    page("idle", 320, Importing::Idle, "", &[]);
    page("not_a_link", 320, Importing::NotALink, "something else", &[]);
    page("detected", 400, Importing::Detected(link.clone()), &link.url, &[]);
    page("duplicate", 400, Importing::Duplicate { link: link.clone(), id: "p".into(), name: "Mix".into() }, &link.url, &[]);
    page("running", 460, Importing::Running { link: link.clone(), job: Some(job(Stage::Matching, 300, 142, 9)) }, "", &entries);
    page("done", 460, Importing::Done { link: link.clone(), job: job(Stage::Done, 300, 300, 9) }, "", &entries);
    page("song", 360, Importing::Done { link: link.clone(), job: job(Stage::Done, 1, 1, 0) }, "", &entries[..1]);
    page("failed", 400, Importing::Failed(Some(Failure::NeedsLogin)), &link.url, &[]);

    check("unreleased", (760, 700), unreleased::artists(&Artists { all: Some(trackers::curated().into()), query: "".into() }, 0, &DARK));
    let song = |title: &str, era: &str, kind: &str, duration_ms, links: &[&str], edit| TrackerSong {
        title: title.into(),
        artist: "Kanye West".into(),
        era: era.into(),
        kind: kind.into(),
        duration_ms,
        quality: Some("CD Quality".into()),
        links: links.iter().map(|link| (*link).into()).collect(),
        edit,
        ..TrackerSong::default()
    };
    let (yandhi, donda, link) = ("Yandhi [V1]", "DONDA [V1]", &["https://pillows.su/f/0123456789abcdef0123456789abcdef"][..]);
    let era = |name: &str, songs| Era { name: name.into(), songs, ..Era::default() };
    let songs = [
        vec![song("Bye Bye Baby", yandhi, "OG File", 201_000, link, false), song("Alien [V2]", yandhi, "OG File", 0, link, false)],
        vec![
            song("Nitrous [V2]", donda, "OG File", 201_000, link, false),
            song("Wolves [V3] [Yedit]", donda, "Full", 244_000, link, true),
            song("Rumored Song", donda, "Rumored", 0, &[], false),
        ],
    ];
    let [first, second] = songs;
    let catalog = Rc::new(ArtistCatalog { artist: "Kanye West".into(), eras: vec![era(yandhi, first), era(donda, second)], fetched_at_ms: 0 });
    let mut artist = |name: &str, height, options: Options| {
        let shown = Rc::new(Shown::new(&catalog, &options));
        let page = Catalog { artist: "Kanye West".into(), songs: Load::Ready(catalog.clone()), options, shown };
        check(name, (900, height), unreleased::artist(&page, 0, &DARK));
    };
    artist("unreleased_albums", 700, Options::default());
    artist("unreleased_open", 900, Options { show_all: true, open: [donda.into()].into(), ..Options::default() });
    artist("unreleased_songs", 900, Options { show_all: true, by_album: false, ..Options::default() });

    let accounts = Accounts { last_fm_works: true, last_fm: Some("someone".into()), ..Accounts::default() };
    let state = Settings {
        theme: ThemeMode::Dark,
        glass: GlassPreference::Auto,
        reduce_motion: false,
        system_title_bar: false,
        autoplay: true,
        all_unreleased: true,
        save_untitled: true,
        crossfade: 4,
        equalizer: EqSettings::default(),
        offline: offline::Settings::default(),
        accounts,
        version: "0",
        discord: true,
        update_check: true,
    };
    check("settings", (860, 2900), settings::settings(&state, 0, &DARK));

    for (step, name) in [(0, "welcome"), (1, "welcome_theme"), (2, "welcome_extras")] {
        check(name, (760, 460), column(vec![welcome::welcome(step, ThemeMode::Dark, &DARK)]).fill());
    }
    let sign_in = |account, cookie: &str, refused| settings::sign_in(&SignIn { account, cookie: cookie.into(), refused }, &DARK);
    check("sign_in_spotify", (760, 460), sign_in(Account::Spotify, "", false));
    check("sign_in_refused", (760, 460), sign_in(Account::YoutubeMusic, "nothing", true));

    let (now, hour) = (1_800_000_000_000, 3_600_000);
    let device = |id: &str, name: &str, last_seen, paired| Row { id: id.into(), name: name.into(), last_seen, paired, this: id == "A" };
    let devices = [device("A", "Velo's PC", None, false), device("B", "Pixel 9", Some(now - 3 * hour), true), device("C", "Laptop", Some(now - 50 * hour), false)];
    let synced = Syncing {
        kinds: [BackendKind::Folder, BackendKind::WebDav, BackendKind::GoogleDrive, BackendKind::Dropbox].into(),
        backend: Some(BackendConfig { kind: BackendKind::WebDav, location: "https://dav.example.com/blossom".into(), username: "velo".into() }),
        name: "Velo's PC".into(),
        typed: "Velo's PC".into(),
        last_sync: Some(now - 120_000),
        busy: false,
        error: Some("server unreachable".into()),
        devices: devices.clone().into(),
    };
    check("sync", (760, 900), sync::sync(&synced, now, 0, &DARK));
    check("sync_scrolled", (760, 500), sync::sync(&synced, now, 0, &DARK));
    check("sync_none", (760, 700), sync::sync(&Syncing { backend: None, devices: [devices[0].clone()].into(), ..synced.clone() }, now, 0, &DARK));
    check("sync_name", (760, 900), sync::sync(&Syncing { typed: "Desk".into(), error: None, last_sync: None, ..synced }, now, 0, &DARK));
    let link = Payload::new("A", "Velo's PC", vec!["192.168.1.20".into()], 53683, &[0; 32]).link();
    let waiting = Pair { code: Code::new(&link), words: Some("bada fehi jolo mipu sava zezo rito gane".into()), ..Pair::default() };
    check("pair", (760, 800), sync::pair(&waiting, 0, &DARK));
    check("pair_failed", (760, 800), sync::pair(&Pair { status: Status::Failed("the other device couldn't be reached".into()), ..waiting }, 0, &DARK));
}

/// A song of `reference/lyrics`, read as the Kotlin test does.
fn song(folder: &Path, name: &str) -> Vec<LyricLine> {
    let path = folder.join(format!("{name}.txt"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let line = |time: Option<i64>, words: &[&str]| {
        let mut text = Vec::new();
        let mut timed = Vec::new();
        for word in words {
            let (word, at) = word.split_once('@').map_or((*word, None), |(word, at)| (word, at.split_once('-')));
            text.push(word);
            if let Some((start, end)) = at {
                timed.push(LyricWord::new(start.parse().expect("a start"), end.parse().expect("an end"), word));
            }
        }
        let time = time.unwrap_or_else(|| timed[0].start);
        LyricLine { words: timed, ..LyricLine::new(time, text.join(" ")) }
    };
    let mut lines: Vec<LyricLine> = Vec::new();
    for row in text.lines() {
        match &row.split_whitespace().collect::<Vec<_>>()[..] {
            ["B", words @ ..] => lines.last_mut().expect("a line to answer").background = Some(Box::new(line(None, words))),
            [time, side, words @ ..] => {
                let alignment = if *side == "E" { LyricAlignment::End } else { LyricAlignment::Start };
                lines.push(LyricLine { alignment, ..line(Some(time.parse().expect("a time")), words) });
            }
            _ => panic!("{}: {row}", path.display()),
        }
    }
    lines
}

/// A lyrics scene of the Kotlin test.
#[derive(Clone, Copy, Default)]
struct Sung<'a> {
    song: Option<&'a str>,
    at: i64,
    jump: Option<i64>,
    still: bool,
    off: bool,
    looking: bool,
}

fn check_lyrics(report: &mut Report, folder: &Path) {
    let moments = [(16, 1), (50, 4), (100, 7), (150, 10), (280, 18), (450, 29), (650, 41)];
    let once = [(0, 0)];
    let words = |at| Sung { song: Some("words"), at, ..Default::default() };
    for at in [0, 3_000, 4_000, 5_000, 5_700, 7_650, 10_000, 14_000, 19_000] {
        check_sung(report, folder, &format!("words_{at}"), words(at), &once);
    }
    check_sung(report, folder, "duet", Sung { song: Some("duet"), at: 8_500, ..Default::default() }, &once);
    check_sung(report, folder, "plain", Sung { song: Some("plain"), ..Default::default() }, &once);
    check_sung(report, folder, "still", Sung { still: true, ..words(4_000) }, &once);
    check_sung(report, folder, "off", Sung { off: true, ..words(4_000) }, &once);
    check_sung(report, folder, "none", Sung::default(), &once);
    check_sung(report, folder, "looking", Sung { looking: true, ..Default::default() }, &[(0, 0), (320, 20), (960, 60)]);
    for (name, from, to) in [("next", 18_600, 21_100), ("gap", 10_500, 11_200), ("back", 27_500, 24_500), ("far", 3_000, 33_100)] {
        check_sung(report, folder, name, Sung { jump: Some(to), ..words(from) }, &moments);
    }
}

fn check_sung(report: &mut Report, folder: &Path, name: &str, scene: Sung, moments: &[(u32, i64)]) {
    let lyrics = match scene.song {
        Some(name) => Lyrics::Found(song(folder, name)),
        None if scene.looking => Lyrics::Looking,
        None => Lyrics::None,
    };
    let reading = Reading { position: scene.at, taken_at: 0.0, jumps: 0, playing: false };
    let panel = Rc::new(RefCell::new(LyricsPanel::new(lyrics, reading)));
    let quality = if scene.off { Quality::Off } else { Quality::Full };
    let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality, reduce_motion: scene.still, scale: 1.0 };
    let mut tree: Tree<Message> = Tree::new(theme, (412.0, 760.0));
    tree.show(View::new(Kind::Widget(panel.clone())).fill());
    let mut frame = 0;
    let mut advance = |tree: &mut Tree<Message>, frames: i64| {
        for _ in 0..frames {
            frame += 1;
            tree.frame(frame * FRAME_NANOS);
        }
    };
    advance(&mut tree, if scene.looking { 1 } else { 130 });
    if let Some(jump) = scene.jump {
        panel.borrow_mut().reading = Reading { position: jump, taken_at: 0.0, jumps: 1, playing: false };
    }
    let mut done = 0;
    for (ms, frames) in moments {
        advance(&mut tree, frames - done);
        done = *frames;
        let image = render((412, 760), |c| tree.draw_over(c, &|c| _ = c.clear(Rgba::argb(0xFF4A2A5E).skia()), &|_, _| None));
        let name = if moments.len() > 1 { format!("lyrics_{name}_{ms}ms") } else { format!("lyrics_{name}") };
        report.check(&name, &image);
    }
}

struct Report<'a> {
    reference: &'a Path,
    out: &'a Path,
    table: String,
    passed: usize,
    failed: Vec<String>,
}

impl Report<'_> {
    fn check(&mut self, name: &str, image: &Image) {
        let png = |image: &Image, dir: &str| {
            let dir = self.out.join(dir);
            std::fs::create_dir_all(&dir).expect("output folder");
            let data = image.encode(None, EncodedImageFormat::PNG, None).expect("PNG");
            std::fs::write(dir.join(format!("{name}.png")), data.as_bytes()).expect("write PNG");
        };
        let outcome = Pixels::load(&self.reference.join(format!("{name}.png"))).map_err(|e| e.to_string()).and_then(|reference| compare(&reference, &Pixels::from_image(image)));
        let row = match &outcome {
            Ok((d, _)) if d.max == 0.0 => "identical | 0 | 0 | 0 % | 0".to_string(),
            Ok((d, map)) => {
                png(image, "rust");
                png(&map.to_image(), "diff");
                let Difference { mean, max, noticeable_share, worst_block, worst_at } = d;
                format!("{} | {mean:.4} | {max:.2} | {:.4} % | {worst_block:.2} at {},{}", if d.passes() { "pass" } else { "**FAIL**" }, noticeable_share * 100.0, worst_at.0, worst_at.1)
            }
            Err(e) => {
                png(image, "rust");
                format!("**FAIL** ({e}) | | | |")
            }
        };
        println!("{name:<34} {row}");
        writeln!(self.table, "| {name} | {row} |").expect("string");
        if outcome.is_ok_and(|(d, _)| d.passes()) { self.passed += 1 } else { self.failed.push(name.into()) }
    }

    fn and(mut self, other: Self) -> Self {
        self.table += &other.table;
        self.passed += other.passed;
        self.failed.extend(other.failed);
        self
    }

    fn finish(self) -> ExitCode {
        let total = self.passed + self.failed.len();
        let results = format!(
            "# Rust renders against Compose\n\nRendered by `m0-compare` with Skia's CPU backend on both sides. A scene passes when at most {} % of its pixels \
             differ by more than {NOTICEABLE} (CIEDE2000), the mean is at most {MAX_MEAN}, and no 8x8 block averages above {MAX_BLOCK_MEAN}.\n\n\
             {} of {total} scenes pass.\n\n| scene | result | mean | max | past {NOTICEABLE} | worst block |\n|---|---|---|---|---|---|\n{}",
            MAX_NOTICEABLE_SHARE * 100.0, self.passed, self.table,
        );
        std::fs::write(self.out.join("results.md"), results).expect("results");
        println!("{} of {total} pass; failed: {:?}", self.passed, self.failed);
        if self.failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let text = args.pop_if(|a| a == "--without-text").is_none();
    let [reference, covers_dir, out] = args.as_slice() else {
        eprintln!("usage: m0-compare COMPOSE_DIR COVERS_DIR OUT_DIR [--without-text]");
        return ExitCode::from(2);
    };
    println!("text: contrast {} gamma {}", surface_props().text_contrast(), surface_props().text_gamma());
    let mut parts: Vec<&(dyn Fn(&mut Report) + Sync)> = vec![&check_glass, &check_backgrounds, &check_sliders];
    let (m0_scenes, lyrics) = (|report: &mut Report| check_m0_scenes(report, covers_dir), |report: &mut Report| check_lyrics(report, &reference.join("../lyrics")));
    if text {
        parts.extend([&check_controls as &(dyn Fn(&mut Report) + Sync), &check_ripples, &check_window, &check_pages, &check_more_pages, &check_wrapped, &m0_scenes, &lyrics]);
    }
    let empty = || Report { reference, out, table: String::new(), passed: 0, failed: Vec::new() };
    let one = |part: &(dyn Fn(&mut Report) + Sync)| {
        let mut report = empty();
        part(&mut report);
        report
    };
    // Side by side, and put together in their order.
    let all = std::thread::scope(|scope| {
        let running: Vec<_> = parts.into_iter().map(|part| scope.spawn(move || one(part))).collect();
        running.into_iter().map(|part| part.join().expect("a part of the comparison")).fold(empty(), Report::and)
    });
    all.finish()
}

fn check_glass(report: &mut Report) {
    for dark in [true, false] {
        for (quality, name) in QUALITIES {
            report.check(&format!("glass_{name}_{}", theme(dark)), &glass_scene(quality, dark));
        }
    }
}

fn check_backgrounds(report: &mut Report) {
    let background = Background::new();
    for dark in [true, false] {
        for ms in [0, 48, 96, 144, 288, 448, 5_008, 12_336, 19_984] {
            let image = render((1280, 720), |c| background.at((1280.0, 720.0), &DEFAULT_PALETTE, dark, phase_at(ms as f64)).draw(c));
            report.check(&format!("background_{}_{ms}ms", theme(dark)), &image);
        }
    }
}

fn check_m0_scenes(report: &mut Report, covers_dir: &Path) {
    let covers: Vec<Image> = (0..covers::COUNT)
        .map(|i| {
            let path = covers_dir.join(format!("cover_{i:03}.jpg"));
            let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            covers::decode(Data::new_copy(&data), CARD as i32).expect("cover")
        })
        .collect();
    for (quality, dark, scrolls) in M0_SCENES {
        let mut scene = Scene::new((1920.0, 1080.0), Look { quality, dark, scale: 1.0 }, covers::COUNT);
        for &scroll in scrolls {
            scene.tree.scroll_to(0, scroll);
            let cover = |url: &std::rc::Rc<str>, _| covers.get(url.parse::<usize>().ok()?).cloned();
            let image = render((1920, 1080), |c| scene.draw(c, STILL_PHASE, &cover));
            let quality = QUALITIES.iter().find(|q| q.0 == quality).expect("quality").1;
            report.check(&format!("m0_{quality}_{}_scroll{scroll}", theme(dark)), &image);
        }
    }
}
