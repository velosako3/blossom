// SPDX-License-Identifier: AGPL-3.0-or-later
//! `FullPlayer`: the page with the big cover.

use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, duration, slider};
use blossom_ui::icons;
use blossom_ui::motion::{Easing, Spec};
use blossom_ui::text::{HEADLINE_SMALL, LABEL_LARGE, LABEL_SMALL, TITLE_MEDIUM};
use blossom_ui::theme::Colors;
use blossom_ui::view::{Align, Overlay, Role, Shadow, View, artwork, column, row, text};

use crate::model::{Destination, Message, Playback, Repeat, Sheet};
use crate::strings::nowplaying as np;

/// `TransportControls`.
fn transport(playback: &Playback, colors: &Colors) -> View<Message> {
    let toggled = |on: bool| if on { colors.accent } else { colors.on_surface_variant };
    let (play_icon, play_name) = if playback.playing { (icons::PAUSE, np::NP_PAUSE) } else { (icons::PLAY_ARROW, np::NP_PLAY) };
    let (repeat_icon, repeat_name) = if playback.repeat == Repeat::One { (icons::REPEAT_ONE, np::NP_REPEAT_ONE) } else { (icons::REPEAT, np::NP_REPEAT) };
    let side = |glyph, name, message| IconButton::new(glyph, name, colors.on_surface, message).size(52.0, 52.0 * 0.55).bare().view();
    row(vec![
        IconButton::new(icons::SHUFFLE, np::NP_SHUFFLE, toggled(playback.shuffle), Message::ToggleShuffle).bare().view(),
        side(icons::SKIP_PREVIOUS, np::NP_PREVIOUS, Message::Previous),
        IconButton::new(play_icon, play_name, colors.on_surface, Message::PlayPause).size(72.0, 36.0).view(),
        side(icons::SKIP_NEXT, np::NP_NEXT, Message::Next),
        IconButton::new(repeat_icon, repeat_name, toggled(playback.repeat != Repeat::Off), Message::CycleRepeat).bare().view(),
    ])
    .fill_width()
    .padding(0.0, 8.0)
    .gap(10.0)
    .main(Align::Center)
    .cross(Align::Center)
}

/// `SeekBar` with the time gone and the time left.
fn seek(playback: &Playback, colors: &Colors) -> View<Message> {
    let length = playback.duration_ms.max(1);
    let shown = (playback.fraction() * length as f32) as i64;
    let time = |words: String| text(words, LABEL_SMALL, colors.on_surface_variant);
    let times = row(vec![time(duration(shown)), row(vec![]).weight(1.0), time(format!("-{}", duration(length - shown)))]);
    column(vec![slider(np::NP_SEEK, playback.fraction(), Message::Seeking, Some(Message::Seek)), times.fill_width()]).fill_width().edges(0.0, 12.0, 0.0, 0.0)
}

/// Where the full player has the lyrics.
pub enum Sung {
    /// Half of a wide page.
    Beside(View<Message>),
    /// In place of the cover, if the button for that is on.
    Instead(Option<View<Message>>),
}

/// `artist` is whose page a click on the names opens.
pub fn full_player(playback: &Playback, artist: Option<&str>, lyrics: Sung, colors: &Colors) -> View<Message> {
    let track = playback.track.as_ref();
    let quiet = colors.on_surface_variant;
    let more = IconButton::new(icons::MORE_HORIZ, np::NP_MORE, colors.on_surface, Message::Show(Sheet::Player)).view();
    let top = vec![
        IconButton::new(icons::KEYBOARD_ARROW_DOWN, np::NP_CLOSE, colors.on_surface, Message::Back).view(),
        row(vec![text(np::NP_NOW_PLAYING, LABEL_LARGE, quiet)]).main(Align::Center).weight(1.0),
        more.enabled(track.is_some()).alpha(if track.is_some() { 1.0 } else { 0.45 }),
    ];
    let shadow = Shadow { radius: 32.0, down: 16.0, color: Rgba::BLACK.with_alpha(0.35) };
    let cover = artwork(track.and_then(|track| track.cover.clone()), 20.0, 72.0).square(360.0).shadow(shadow);

    let words = |choose: fn(&crate::model::Track) -> &std::rc::Rc<str>| track.map_or_else(|| "".into(), |track| choose(track).clone());
    let mut artists = text(words(|track| &track.artists), TITLE_MEDIUM, quiet).marquee();
    if let Some(id) = artist {
        artists = artists.ripple(quiet).on_click(Message::Open(Destination::Artist(id.into()))).role(Role::Button, np::NP_GO_ARTIST);
    }
    let names = column(vec![text(words(|track| &track.title), HEADLINE_SMALL, colors.on_surface).marquee(), artists]).weight(1.0);
    let mut title = vec![names];
    if let (Some(_), Some(liked)) = (track, playback.liked) {
        let (glyph, name, tint) = if liked { (icons::FAVORITE, np::NP_UNLIKE, colors.accent) } else { (icons::FAVORITE_BORDER, np::NP_LIKE, colors.on_surface) };
        title.push(IconButton::new(glyph, name, tint, Message::ToggleLike).bare().view());
    }
    let queue = IconButton::new(icons::QUEUE_MUSIC, np::NP_QUEUE, quiet, Message::Show(Sheet::Queue)).bare().view();
    let (beside, cover, words) = match lyrics {
        Sung::Beside(lyrics) => (Some(lyrics.key(1).weight(1.0).fill_height()), cover, None),
        Sung::Instead(shown) => {
            let tint = if shown.is_some() { colors.accent } else { quiet };
            let toggle = IconButton::new(icons::LYRICS, np::NP_LYRICS, tint, Message::ToggleLyrics).bare().view();
            // `Crossfade`: each fades over the other.
            let fade = Spec::Tween { ms: 280, easing: Easing::FAST_OUT_SLOW_IN };
            let all = Overlay { left: Some(0.0), top: Some(0.0), right: Some(0.0), bottom: Some(0.0) };
            let (key, view) = shown.map_or((0, row(vec![cover]).main(Align::Center).cross(Align::Center)), |lyrics| (1, row(vec![lyrics])));
            (None, row(vec![view.key(key).overlay(all).replaces(fade, fade)]).fill(), Some(toggle))
        }
    };
    let below = column(vec![
        row(title).fill_width().cross(Align::Center),
        seek(playback, colors),
        transport(playback, colors),
        row(words.into_iter().chain([row(vec![]).weight(1.0), queue]).collect()).fill_width().edges(0.0, 0.0, 0.0, 8.0),
    ]);
    let player = column(vec![
        row(vec![cover]).fill_width().weight(1.0),
        row(vec![below.weight(1.0).max_width(520.0).edges(0.0, 20.0, 0.0, 0.0)]).fill_width().main(Align::Center),
    ]);
    let halves = [Some(player.key(0).weight(1.0).fill_height()), beside].into_iter().flatten().collect();
    column(vec![row(top).fill_width().padding(0.0, 8.0).cross(Align::Center), row(halves).gap(32.0).fill_width().weight(1.0)]).fill().padding(20.0, 0.0)
}
