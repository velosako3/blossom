// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ExpandedShell` and `PlayerBar`: a sidebar, the page, a panel on the right, and the player along the bottom.

use blossom_ui::components::{IconButton, chip, sidebar_item, slider};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, HEADLINE_MEDIUM, LABEL_MEDIUM, TITLE_SMALL};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Overlay, Role, View, artwork, column, icon, row, text};

use crate::model::{Message, Page, Panel, Playback, Repeat};
use crate::strings::{app, nowplaying as np};

const EDGE: f32 = 12.0;
const BAR: f32 = 88.0;
/// How much of the page's bottom the player bar covers. The page runs under it, so lists end this much earlier.
pub const BAR_SPACE: f32 = BAR + EDGE;

/// The whole window. `page` is the screen of the current [`Page`], `panel` what the right side shows.
pub fn shell(current: Page, page: View<Message>, panel: Option<(Panel, View<Message>)>, playback: &Playback, colors: &Colors) -> View<Message> {
    let mut middle = vec![
        row(vec![sidebar(current, colors)]).edges(0.0, 0.0, 0.0, BAR_SPACE).fill_height(),
        column(vec![page.fill()]).weight(1.0).fill_height().page(),
    ];
    middle.extend(panel.map(|(panel, content)| right_panel(panel, content, colors)));
    let bar = player_bar(playback, colors).overlay(Overlay { left: Some(EDGE), right: Some(EDGE), bottom: Some(EDGE), top: None });
    row(vec![row(middle).fill().gap(EDGE), bar]).fill().padding(EDGE, EDGE)
}

fn sidebar(current: Page, colors: &Colors) -> View<Message> {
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
        row(vec![text(app::NO_PLAYLISTS_YET, BODY_MEDIUM, colors.on_surface_variant)]).padding(12.0, 0.0),
    ])
    .width(260.0)
    .fill_height()
    .padding(12.0, 12.0)
    .gap(2.0)
    .glass(RADIUS_LARGE, true)
}

fn right_panel(panel: Panel, content: View<Message>, colors: &Colors) -> View<Message> {
    let choice = |which, label| chip(label, None, which == panel, colors, Message::ShowPanel(which));
    let inside = column(vec![
        row(vec![choice(Panel::Queue, app::PANEL_QUEUE), choice(Panel::Lyrics, app::PANEL_LYRICS)]).gap(8.0).edges(0.0, 0.0, 0.0, 12.0),
        content.fill(),
    ]);
    row(vec![row(vec![inside.fill()]).padding(16.0, 16.0).width(360.0).fill_height().glass(RADIUS_LARGE, false)]).edges(0.0, 0.0, 0.0, BAR_SPACE).fill_height()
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
    let left = left.on_click(Message::OpenNowPlaying).enabled(track.is_some()).role(Role::Button, np::NP_NOW_PLAYING);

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
