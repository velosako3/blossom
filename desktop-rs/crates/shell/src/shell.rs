// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ExpandedShell` and `PlayerBar`: a sidebar, the page, a panel on the right, and the player along the bottom.

use std::rc::Rc;

use blossom_library::Summary;
use blossom_ui::components::{IconButton, chip, duration, mosaic, sidebar_entry, sidebar_item, slider};
use blossom_ui::icons;
use blossom_ui::motion::Spec;
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, HEADLINE_MEDIUM, LABEL_MEDIUM, LABEL_SMALL, TITLE_SMALL};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Fill, Kind, Lazy, Overlay, Role, View, artwork, column, icon, row, text};

use crate::library::covers;
use crate::model::{Destination, Message, Page, Panel, Playback, Repeat, Track};
use crate::strings::{app, lyrics as ly, nowplaying as np};

const EDGE: f32 = 12.0;
const BAR: f32 = 88.0;
/// How much of the page's bottom the player bar covers. The page runs under it, so lists end this much earlier.
pub const BAR_SPACE: f32 = BAR + EDGE;

const SIDEBAR: f32 = 260.0;
/// What a window is wider than its page without the panel on the right.
const BESIDE_PAGE: f32 = SIDEBAR + 3.0 * EDGE;
pub const RIGHT_PANEL: f32 = 360.0;
/// `spring()`.
pub const PANEL_SPRING: Spec = Spec::Spring { damping: 1.0, stiffness: 1_500.0 };

pub(crate) const TITLE_BAR: f32 = 40.0;

/// How large the page is in a window of this size, in dp.
pub fn page_size((width, height): (f32, f32), title_bar: bool, panel: Option<f32>) -> (f32, f32) {
    let width = width - BESIDE_PAGE - panel.map_or(0.0, |panel| panel + EDGE);
    (width.max(1.0), (height - 2.0 * EDGE - if title_bar { TITLE_BAR } else { 0.0 }).max(1.0))
}

/// What the sidebar shows.
pub struct Sidebar<'a> {
    pub page: Page,
    /// None while there is no library.
    pub playlists: Option<&'a Rc<[Summary]>>,
    pub version: u64,
    pub current: &'a Destination,
}

/// What the right side shows, and how wide it is at the moment, in dp.
pub struct Side {
    /// None on its way out.
    pub panel: Option<Panel>,
    pub content: View<Message>,
    pub width: f32,
}

/// The whole window. `page` is the screen of the current [`Page`], `panel` what the right side shows. The full player
/// has controls of its own, so there the bar steps aside.
pub fn shell(side: &Sidebar, page: View<Message>, panel: Option<Side>, playback: &Playback, colors: &Colors) -> View<Message> {
    let bar_space = if *side.current == Destination::NowPlaying { 0.0 } else { BAR_SPACE };
    let mut middle = vec![
        row(vec![sidebar(side, colors)]).edges(0.0, 0.0, 0.0, bar_space).fill_height(),
        column(vec![page.fill()]).weight(1.0).fill_height().page(),
    ];
    middle.extend(panel.map(|side| {
        let panel = right_panel(side.panel, side.content, bar_space, colors);
        if side.width == RIGHT_PANEL && side.panel.is_some() {
            return panel;
        }
        // Its right edge stays where it is, and the page makes room for it.
        let panel = row(vec![panel]).overlay(Overlay { right: Some(0.0), top: Some(0.0), bottom: Some(0.0), left: None });
        row(vec![panel]).width(side.width).fill_height().clip(0.0)
    }));
    let mut children = vec![row(middle).fill().gap(EDGE)];
    if bar_space > 0.0 {
        children.push(player_bar(playback, colors).overlay(Overlay { left: Some(EDGE), right: Some(EDGE), bottom: Some(EDGE), top: None }));
    }
    row(children).fill().padding(EDGE, EDGE)
}

fn sidebar(side: &Sidebar, colors: &Colors) -> View<Message> {
    let current = side.page;
    let item = |page: Page, label, chosen, plain| sidebar_item(label, Some(if page == current { chosen } else { plain }), page == current, colors, Message::Go(page));
    column(vec![
        row(vec![text(app::APP_NAME, HEADLINE_MEDIUM, colors.on_surface)]).edges(12.0, 8.0, 0.0, 12.0),
        column(vec![
            item(Page::Home, app::NAV_HOME, icons::HOME, icons::HOME_OUTLINED),
            item(Page::Search, app::NAV_SEARCH, icons::SEARCH, icons::SEARCH),
            item(Page::Library, app::NAV_LIBRARY, icons::LIBRARY_MUSIC, icons::LIBRARY_MUSIC_OUTLINED),
            item(Page::Stats, app::NAV_STATS, icons::QUERY_STATS, icons::QUERY_STATS_OUTLINED),
            item(Page::Settings, app::NAV_SETTINGS, icons::SETTINGS, icons::SETTINGS_OUTLINED),
        ])
        .fill_width(),
        row(vec![text(app::NAV_PLAYLISTS, LABEL_MEDIUM, colors.on_surface_variant)]).edges(12.0, 20.0, 0.0, 6.0),
        side.playlists.map_or_else(|| row(vec![text(app::NO_PLAYLISTS_YET, BODY_MEDIUM, colors.on_surface_variant)]).padding(12.0, 0.0), |all| playlists(all, side, colors)),
    ])
    .width(SIDEBAR)
    .fill_height()
    .padding(12.0, 12.0)
    .gap(2.0)
    .glass(RADIUS_LARGE, true)
}

fn playlists(all: &Rc<[Summary]>, side: &Sidebar, colors: &Colors) -> View<Message> {
    let open = if let Destination::Own(id) = side.current { Some(id.clone()) } else { None };
    let (all, count, colors) = (all.clone(), all.len(), *colors);
    let item = move |i: usize| {
        let list = &all[i];
        let selected = open.as_deref() == Some(&*list.id);
        sidebar_entry(list.name.as_str(), Some(mosaic(&covers(list), 28.0)), selected, &colors, Message::Open(Destination::Own(list.id.as_str().into())))
    };
    let lazy = Lazy { version: side.version, gap: 0.0, end: 0.0, bar: Some(0.0), count: Rc::new(move |_| count), row: Rc::new(move |_, i| item(i)) };
    View::new(Kind::Lazy(lazy)).fill()
}

fn right_panel(panel: Option<Panel>, content: View<Message>, bar_space: f32, colors: &Colors) -> View<Message> {
    let choice = |which, label| chip(label, None, Some(which) == panel, colors, Message::ShowPanel(which));
    let inside = column(vec![
        row(vec![choice(Panel::Queue, app::PANEL_QUEUE), choice(Panel::Lyrics, app::PANEL_LYRICS)]).gap(8.0).edges(0.0, 0.0, 0.0, 12.0),
        content.fill(),
    ]);
    row(vec![row(vec![inside.fill()]).padding(16.0, 16.0).width(RIGHT_PANEL).fill_height().glass(RADIUS_LARGE, false)]).edges(0.0, 0.0, 0.0, bar_space).fill_height()
}

/// The lyrics in the panel on the right, with the button that lets them fill the window.
pub fn side_lyrics(lyrics: View<Message>, colors: &Colors) -> View<Message> {
    let larger = IconButton::new(icons::FULLSCREEN, ly::LYRICS_FULL_SCREEN, colors.on_surface, Message::FullScreenLyrics(true)).bare().view();
    row(vec![lyrics, larger.overlay(Overlay { top: Some(8.0), right: Some(8.0), ..Default::default() })])
}

/// `FullScreenLyrics`: nothing but the lyrics, a small player and the way out.
pub fn full_screen_lyrics(lyrics: View<Message>, playback: &Playback, colors: &Colors) -> View<Message> {
    let everywhere = Overlay { left: Some(0.0), top: Some(0.0), right: Some(0.0), bottom: Some(0.0) };
    let close = IconButton::new(icons::CLOSE, app::LYRICS_CLOSE_FULL_SCREEN, colors.on_surface, Message::FullScreenLyrics(false)).view();
    let mut children = vec![row(vec![lyrics.weight(1.0).max_width(900.0)]).main(Align::Center).fill().edges(0.0, 0.0, 0.0, 96.0)];
    if let Some(track) = &playback.track {
        let player = row(vec![mini_player(track, playback, colors).weight(1.0)]).weight(1.0).max_width(560.0).padding(16.0, 16.0);
        children.push(row(vec![player]).main(Align::Center).overlay(Overlay { top: None, ..everywhere }));
    }
    children.push(close.overlay(Overlay { top: Some(16.0), right: Some(16.0), ..Default::default() }));
    row(children).overlay(everywhere).modal()
}

/// `MiniPlayer`. It closes the full-screen lyrics it lies on.
fn mini_player(track: &Track, playback: &Playback, colors: &Colors) -> View<Message> {
    let quiet = colors.on_surface_variant;
    let length = playback.duration_ms;
    let gone = duration(if length > 0 { playback.position_ms.min(length) } else { playback.position_ms });
    let times = if length > 0 { format!("{gone} / {}", duration(length)) } else { gone };
    let (glyph, name) = if playback.playing { (icons::PAUSE, np::NP_PAUSE) } else { (icons::PLAY_ARROW, np::NP_PLAY) };
    let words = column(vec![text(track.title.clone(), TITLE_SMALL, colors.on_surface).marquee(), text(track.artists.clone(), BODY_SMALL, quiet).marquee()]);
    let line = |share: f32, color| column(vec![]).width(share).height(2.0).background(Fill::solid(color));
    let whole = Overlay { left: Some(0.0), right: Some(0.0), bottom: Some(0.0), top: None };
    let share = (playback.position_ms as f32 / length.max(1) as f32).clamp(0.0, 1.0);
    let rest = (1.0 - share).max(f32::EPSILON);
    let done = row(vec![line(0.0, colors.accent).weight(share.max(f32::EPSILON)), column(vec![]).weight(rest)]).overlay(whole);
    row(vec![
        artwork(track.cover.clone(), 10.0, 24.0).size(40.0, 40.0),
        words.weight(1.0).padding(12.0, 0.0),
        row(vec![text(times, LABEL_SMALL, quiet)]).edges(0.0, 0.0, 4.0, 0.0),
        IconButton::new(glyph, name, colors.on_surface, Message::PlayPause).size(44.0, 22.0).bare().view(),
        IconButton::new(icons::SKIP_NEXT, np::NP_NEXT, colors.on_surface, Message::Next).size(40.0, 22.0).bare().view(),
        column(vec![]).height(2.0).background(Fill::solid(colors.on_surface.with_alpha(0.15))).overlay(whole),
        done,
    ])
    .height(64.0)
    .padding(12.0, 0.0)
    .cross(Align::Center)
    .glass(22.0, true)
    .on_click(Message::FullScreenLyrics(false))
    .ripple(colors.on_surface)
    .role(Role::Button, np::NP_NOW_PLAYING)
}

fn player_bar(playback: &Playback, colors: &Colors) -> View<Message> {
    let track = playback.track.as_ref();
    let quiet = colors.on_surface_variant;
    let toggled = |on: bool| if on { colors.accent } else { quiet };

    let mut left = vec![
        artwork(track.and_then(|t| t.cover.clone()), 12.0, 24.0).size(56.0, 56.0),
        column(vec![
            text(track.map_or_else(|| "".into(), |t| t.title.clone()), TITLE_SMALL, colors.on_surface),
            text(track.map_or_else(|| "".into(), |t| t.artists.clone()), BODY_SMALL, quiet),
        ])
        .padding(12.0, 0.0),
    ];
    if let (Some(_), Some(liked)) = (track, playback.liked) {
        let (glyph, name) = if liked { (icons::FAVORITE, np::NP_UNLIKE) } else { (icons::FAVORITE_BORDER, np::NP_LIKE) };
        left.push(IconButton::new(glyph, name, toggled(liked), Message::ToggleLike).size(40.0, 20.0).bare().view());
    }
    let left = row(left).cross(Align::Center).weight(1.0).fill_height();
    let left = left.ripple(colors.on_surface).on_click(Message::OpenNowPlaying).enabled(track.is_some()).role(Role::Button, np::NP_NOW_PLAYING);

    let (play_icon, play_name) = if playback.playing { (icons::PAUSE, np::NP_PAUSE) } else { (icons::PLAY_ARROW, np::NP_PLAY) };
    let (repeat_icon, repeat_name) = if playback.repeat == Repeat::One { (icons::REPEAT_ONE, np::NP_REPEAT_ONE) } else { (icons::REPEAT, np::NP_REPEAT) };
    let transport = row(vec![
        IconButton::new(icons::SHUFFLE, np::NP_SHUFFLE, toggled(playback.shuffle), Message::ToggleShuffle).bare().view(),
        IconButton::new(icons::SKIP_PREVIOUS, np::NP_PREVIOUS, colors.on_surface, Message::Previous).size(40.0, 22.0).bare().view(),
        IconButton::new(play_icon, play_name, colors.on_surface, Message::PlayPause).view(),
        IconButton::new(icons::SKIP_NEXT, np::NP_NEXT, colors.on_surface, Message::Next).size(40.0, 22.0).bare().view(),
        IconButton::new(repeat_icon, repeat_name, toggled(playback.repeat != Repeat::Off), Message::CycleRepeat).bare().view(),
    ]);
    let seek = slider(np::NP_SEEK, playback.fraction(), Message::Seeking, Some(Message::Seek)).height(28.0);
    let middle = column(vec![transport.gap(10.0).main(Align::Center).cross(Align::Center), seek]).cross(Align::Center).weight(1.4);

    let panel = |glyph, name, panel| IconButton::new(glyph, name, colors.on_surface, Message::TogglePanel(panel)).size(40.0, 20.0).bare().view();
    let right = row(vec![
        icon(icons::VOLUME_UP, 20.0, quiet),
        row(vec![slider(np::NP_VOLUME, playback.volume, Message::Volume, None)]).width(110.0).padding(8.0, 0.0),
        panel(icons::LYRICS, np::NP_LYRICS, Panel::Lyrics),
        panel(icons::QUEUE_MUSIC, np::NP_QUEUE, Panel::Queue),
    ]);
    let right = right.main(Align::End).cross(Align::Center).weight(1.0);
    row(vec![left, middle, right]).height(BAR).padding(16.0, 0.0).cross(Align::Center).glass(RADIUS_LARGE, true)
}
