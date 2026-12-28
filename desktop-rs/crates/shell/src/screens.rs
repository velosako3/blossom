// SPDX-License-Identifier: AGPL-3.0-or-later
//! The pages in the middle of the window, and what the panel on the right holds. A list keeps its rows until its
//! `version` changes, so every change of what a page shows needs a new one.

use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use blossom_library::stats::Period;
use blossom_sources::ytm::{ArtistPage, HomeItem, HomeSection};
use blossom_sources::{self as sources, names};
use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, artist_row, button, chip, duration, list_item, media_card, media_row, text_field};
use blossom_ui::icons;
use blossom_ui::motion::Spec;
use blossom_ui::text::{BODY_LARGE, BODY_MEDIUM, DISPLAY_SMALL, HEADLINE_LARGE, HEADLINE_MEDIUM, LABEL_LARGE, LABEL_MEDIUM, LABEL_SMALL, PLAIN, TITLE_LARGE, TITLE_MEDIUM};
use blossom_ui::theme::{Colors, RADIUS_FULL, RADIUS_LARGE};
use blossom_ui::view::{Align, How, Kind, Lazy, Overlay, Shadow, View, artwork, centered, column, icon, lines, row, spinner, strip, text};

use crate::library::drag_handle;
use crate::model::{Collection, Destination, Load, Message, OfflineHome, Results, Search, SearchTab};
use crate::shell::{BAR_SPACE, TITLE_BAR};
use crate::wrapped;
use crate::strings::{album, app, artist, home as h, nowplaying as np, search as s};

const CARD: f32 = 152.0;

pub(crate) fn fill(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    values.iter().enumerate().fold(text.to_owned(), |text, (i, value)| {
        let value = value.to_string();
        text.replace(&format!("%{}$s", i + 1), &value).replace(&format!("%{}$d", i + 1), &value)
    })
}

pub(crate) fn at(left: f32, top: f32, right: f32, bottom: f32, view: View<Message>) -> View<Message> {
    row(vec![view]).edges(left, top, right, bottom)
}

/// Rows below each other, with room for the player bar after the last.
pub(crate) fn list(version: u64, gap: f32, count: usize, row: impl Fn(usize) -> View<Message> + 'static) -> View<Message> {
    let lazy = Lazy { version, gap, end: 24.0 + BAR_SPACE, bar: Some(BAR_SPACE), count: Rc::new(move |_| count), row: Rc::new(move |_, i| row(i)) };
    View::new(Kind::Lazy(lazy)).fill()
}

/// `verticalScrollWithBar`: a page of a few parts that scrolls as one piece, so that its scrollbar knows how long it is.
/// `edge` is the room above and below the parts.
pub(crate) fn scrolling(version: u64, gap: f32, edge: f32, count: usize, part: impl Fn(usize) -> View<Message> + 'static) -> View<Message> {
    let all = move |_| column((0..count).map(|i| row(vec![part(i)]).fill_width()).collect()).fill_width().gap(gap).edges(16.0, edge, 16.0, edge + BAR_SPACE);
    let lazy = Lazy { version, gap: 0.0, end: 0.0, bar: Some(BAR_SPACE), count: Rc::new(|_| 1), row: Rc::new(move |_, i| all(i)) };
    View::new(Kind::Lazy(lazy)).fill()
}

fn loading(colors: &Colors) -> View<Message> {
    column(vec![spinner(colors.accent)]).fill().main(Align::Center).cross(Align::Center)
}

fn failed(what: &str, again: &str, colors: &Colors) -> View<Message> {
    let children = vec![text(what, PLAIN, colors.on_surface_variant), button(again, None, false, true, colors, Message::Retry)];
    column(children).fill().gap(12.0).main(Align::Center).cross(Align::Center)
}

fn some(text: String) -> Option<Rc<str>> {
    (!text.trim().is_empty()).then(|| text.into())
}

pub(crate) fn cover(url: &Option<String>) -> Option<Rc<str>> {
    url.as_deref().map(Into::into)
}

/// Albums can stand among playlists; their IDs tell.
fn album_or_playlist(id: &str) -> Message {
    Message::Open(if id.starts_with("MPRE") { Destination::Album(id.into()) } else { Destination::Playlist(id.into()) })
}

pub(crate) fn song_row(tracks: &Arc<[sources::Track]>, index: usize, subtitle: String, colors: &Colors) -> View<Message> {
    let track = &tracks[index];
    let time = (track.duration_ms > 0).then(|| duration(track.duration_ms).into());
    let play = Message::PlayAll { tracks: tracks.clone(), index, shuffle: false };
    media_row(track.title.as_str().into(), Some(subtitle.into()), cover(&track.artwork_url), time, Vec::new(), colors, play)
}

pub fn home(state: &Load<Rc<[HomeSection]>>, offered: Option<Period>, version: u64, colors: &Colors) -> View<Message> {
    let sections = match state {
        Load::Loading => return loading(colors),
        Load::Failed => return failed(h::HOME_FAILED, h::HOME_RETRY, colors),
        Load::Ready(sections) => sections.clone(),
    };
    let colors = *colors;
    list(version, 16.0, 1 + sections.len(), move |i| match i {
        0 => top(20.0, &offered, &colors),
        _ => section_card(&sections[i - 1], &colors),
    })
}

/// The title of Home, `left` dp from the side, and perhaps a Wrapped.
fn top(left: f32, offered: &Option<Period>, colors: &Colors) -> View<Message> {
    let mut parts = vec![at(left, 12.0, 0.0, 0.0, text(h::HOME_TITLE, HEADLINE_LARGE, colors.on_surface))];
    parts.extend(offered.as_ref().map(|period| wrapped::banner(period, colors)));
    column(parts).fill_width()
}

fn section_card(section: &HomeSection, colors: &Colors) -> View<Message> {
    // A song plays with the other songs of its section after it.
    let song = |item: &HomeItem| if let HomeItem::Song(track) = item { Some(track.clone()) } else { None };
    let songs: Arc<[sources::Track]> = section.items.iter().filter_map(song).collect();
    let mut nth = 0;
    let mut play = |_: &sources::Track| {
        nth += 1;
        Message::PlayAll { tracks: songs.clone(), index: nth - 1, shuffle: false }
    };
    let cards = section.items.iter().map(|item| card(item, &mut play, |album| some(names(&album.artists)), colors)).collect();
    let mut children = Vec::new();
    children.extend(section.strapline.as_ref().map(|line| at(16.0, 0.0, 16.0, 0.0, text(line.to_uppercase(), LABEL_SMALL, colors.on_surface_variant))));
    children.push(at(16.0, 0.0, 16.0, 0.0, text(section.title.as_str(), TITLE_LARGE, colors.on_surface)));
    children.push(strip(cards).gap(14.0).padding(16.0, 12.0));
    row(vec![column(children).weight(1.0).padding(0.0, 16.0).glass(RADIUS_LARGE, false)]).fill_width().padding(12.0, 0.0)
}

fn card(item: &HomeItem, play: &mut dyn FnMut(&sources::Track) -> Message, about_album: impl Fn(&sources::AlbumSummary) -> Option<Rc<str>>, colors: &Colors) -> View<Message> {
    let card = |title: &str, subtitle, url: &Option<String>, circle, message| media_card(title.into(), subtitle, cover(url), circle, CARD, colors, message);
    match item {
        HomeItem::Song(track) => card(&track.title, some(track.artist_names()), &track.artwork_url, false, play(track)),
        HomeItem::Album(album) => card(&album.title, about_album(album), &album.artwork_url, false, album_or_playlist(&album.id)),
        HomeItem::Artist(artist) => card(&artist.name, None, &artist.artwork_url, true, Message::Open(Destination::Artist(artist.id.as_str().into()))),
        HomeItem::Playlist(list) => card(&list.title, list.author.as_deref().map(Into::into), &list.artwork_url, false, Message::Open(Destination::Playlist(list.id.as_str().into()))),
    }
}

pub fn search(state: &Search, version: u64, colors: &Colors) -> View<Message> {
    let clear = || IconButton::new(icons::CLOSE, s::SEARCH_CLEAR, colors.on_surface, Message::Query(String::new())).size(32.0, 18.0).bare().view();
    let trailing = (!state.query.is_empty()).then(clear);
    let field = text_field(state.query.clone(), s::SEARCH_PLACEHOLDER.into(), icons::SEARCH, trailing, colors, Message::Query, Some(Message::CommitQuery));
    let mut children = vec![at(20.0, 12.0, 0.0, 12.0, text(s::SEARCH_TITLE, HEADLINE_LARGE, colors.on_surface)), at(16.0, 0.0, 16.0, 0.0, field).fill_width()];
    let blank = state.query.trim().is_empty();
    if state.offline {
        let notice = lines(s::SEARCH_OFFLINE, BODY_MEDIUM, colors.on_surface_variant, 4);
        children.push(row(vec![notice.weight(1.0)]).fill_width().padding(20.0, 8.0));
    }
    if !blank && !state.offline {
        let tabs = [(SearchTab::Songs, s::SEARCH_TAB_SONGS), (SearchTab::Albums, s::SEARCH_TAB_ALBUMS), (SearchTab::Artists, s::SEARCH_TAB_ARTISTS), (SearchTab::Playlists, s::SEARCH_TAB_PLAYLISTS)];
        let chips = tabs.map(|(tab, label)| chip(label, None, tab == state.tab, colors, Message::Tab(tab)));
        children.push(row(chips.into()).padding(16.0, 12.0).gap(8.0));
    }
    children.push(if blank {
        recents(&state.recents, version, colors).key(0)
    } else if state.failed {
        column(vec![failed(s::SEARCH_FAILED, s::SEARCH_RETRY, colors)]).fill().padding(24.0, 24.0).key(1)
    } else {
        results(state, version, colors).key(2)
    });
    column(children)
}

fn recents(recents: &Rc<[Rc<str>]>, version: u64, colors: &Colors) -> View<Message> {
    let (recents, colors) = (recents.clone(), *colors);
    let lazy = Lazy {
        version,
        gap: 0.0,
        end: 12.0 + BAR_SPACE,
        bar: Some(BAR_SPACE),
        count: Rc::new({ let count = 1 + recents.len(); move |_| count }),
        row: Rc::new(move |_, i| {
            if i == 0 {
                let label = if recents.is_empty() { s::SEARCH_NO_RECENT } else { s::SEARCH_RECENT };
                return at(20.0, 20.0, 20.0, 8.0, text(label, LABEL_LARGE, colors.on_surface_variant)).fill_width();
            }
            let query = &recents[i - 1];
            let remove = IconButton::new(icons::CLOSE, s::SEARCH_REMOVE_RECENT, colors.on_surface, Message::RemoveRecent(query.clone())).size(36.0, 18.0).bare().view();
            let clock = icon(icons::HISTORY, 24.0, colors.on_surface_variant);
            in_list(list_item(query.clone(), None, Some(clock), vec![remove], &colors, Message::Query(query.to_string())))
        }),
    };
    View::new(Kind::Lazy(lazy)).fill()
}

/// A list row with the 8 dp its list keeps free at both sides.
/// Tells a row of a list from the others wherever it goes.
pub(crate) fn key_of(what: impl Hash) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn in_list(item: View<Message>) -> View<Message> {
    row(vec![item.weight(1.0)]).fill_width().padding(8.0, 0.0)
}

fn results(state: &Search, version: u64, colors: &Colors) -> View<Message> {
    let tab = if state.offline { SearchTab::Songs } else { state.tab };
    let count = |found: &Results| match tab {
        SearchTab::Songs => found.songs.len(),
        SearchTab::Albums => found.albums.len(),
        SearchTab::Artists => found.artists.len(),
        SearchTab::Playlists => found.playlists.len(),
    };
    let Some(found) = state.results.clone() else { return list(version, 0.0, 0, |_| row(vec![])) };
    let count = count(&found);
    if count == 0 {
        let nothing = text(fill(s::SEARCH_NO_RESULTS, &[&state.query.trim()]), PLAIN, colors.on_surface_variant);
        return at(24.0, 24.0, 24.0, 24.0, nothing).fill();
    }
    let colors = *colors;
    list(version, 0.0, count, move |i| {
        in_list(match tab {
            SearchTab::Songs => song_row(&found.songs, i, found.songs[i].artist_names(), &colors),
            SearchTab::Albums => {
                let album = &found.albums[i];
                let about: Vec<String> = [some(names(&album.artists)).map(|n| n.to_string()), album.year.map(|y| y.to_string())].into_iter().flatten().collect();
                media_row(album.title.as_str().into(), Some(about.join(" · ").into()), cover(&album.artwork_url), None, Vec::new(), &colors, album_or_playlist(&album.id))
            }
            SearchTab::Artists => {
                let artist = &found.artists[i];
                artist_row(artist.name.as_str().into(), cover(&artist.artwork_url), &colors, Message::Open(Destination::Artist(artist.id.as_str().into())))
            }
            SearchTab::Playlists => {
                let list = &found.playlists[i];
                let open = Message::Open(Destination::Playlist(list.id.as_str().into()));
                media_row(list.title.as_str().into(), list.author.as_deref().map(Into::into), cover(&list.artwork_url), None, Vec::new(), &colors, open)
            }
        })
    })
}

/// `ScreenTopBar`.
pub fn top_bar(title: &str, can_go_back: bool, colors: &Colors) -> View<Message> {
    let mut children = Vec::new();
    if can_go_back {
        children.push(IconButton::new(icons::ARROW_BACK, app::NAV_BACK, colors.on_surface, Message::Back).view());
    }
    children.push(text(title, HEADLINE_LARGE, colors.on_surface).weight(1.0));
    row(children).fill_width().padding(16.0, 12.0).gap(12.0).cross(Align::Center)
}

/// The big round or square picture at the top of a page, with what is under it.
struct Header {
    cover: Option<Rc<str>>,
    size: f32,
    radius: f32,
    icon: f32,
    words: Vec<View<Message>>,
    play: &'static str,
    shuffle: &'static str,
}

fn header(header: Header, tracks: &Arc<[sources::Track]>, colors: &Colors) -> View<Message> {
    let play = |shuffle| Message::PlayAll { tracks: tracks.clone(), index: 0, shuffle };
    let shadow = Shadow { radius: 32.0, down: 12.0, color: Rgba::BLACK.with_alpha(0.35) };
    let mut children = vec![
        top_bar("", true, colors),
        at(0.0, 8.0, 0.0, 0.0, artwork(header.cover, header.radius, header.icon).size(header.size, header.size).shadow(shadow)),
    ];
    children.extend(header.words);
    let any = !tracks.is_empty();
    children.push(
        row(vec![button(header.play, Some(icons::PLAY_ARROW), true, any, colors, play(false)), button(header.shuffle, Some(icons::SHUFFLE), false, any, colors, play(true))])
            .padding(0.0, 20.0)
            .gap(12.0),
    );
    column(children).fill_width().cross(Align::Center)
}

pub fn collection(state: &Load<Collection>, version: u64, colors: &Colors) -> View<Message> {
    let page = match state {
        Load::Loading => return loading(colors),
        Load::Failed => return failed(album::ALBUM_FAILED, album::ALBUM_RETRY, colors),
        Load::Ready(page) => page.clone(),
    };
    let colors = *colors;
    list(version, 0.0, 1 + page.tracks.len(), move |i| {
        if i > 0 {
            return in_list(song_row(&page.tracks, i - 1, page.tracks[i - 1].artist_names(), &colors));
        }
        let mut words = vec![at(24.0, 20.0, 24.0, 0.0, centered(page.title.clone(), HEADLINE_MEDIUM, colors.on_surface))];
        words.extend(page.subtitle.clone().map(|line| at(24.0, 0.0, 24.0, 0.0, centered(line, BODY_LARGE, colors.on_surface_variant))));
        words.push(at(0.0, 4.0, 0.0, 0.0, text(fill(album::ALBUM_TRACKS, &[&page.tracks.len()]), LABEL_MEDIUM, colors.on_surface_variant)));
        let top = Header { cover: page.cover.clone(), size: 240.0, radius: 20.0, icon: 64.0, words, play: album::ALBUM_PLAY, shuffle: album::ALBUM_SHUFFLE };
        header(top, &page.tracks, &colors)
    })
}

const TOP_SONGS: usize = 5;

/// `songs` are the page's top songs, shared with the rows that play them.
pub fn artist(state: &Load<(Rc<ArtistPage>, Arc<[sources::Track]>)>, version: u64, colors: &Colors) -> View<Message> {
    let (page, songs) = match state {
        Load::Loading => return loading(colors),
        Load::Failed => return failed(artist::ARTIST_FAILED, artist::ARTIST_RETRY, colors),
        Load::Ready(ready) => ready.clone(),
    };
    let colors = *colors;
    let shown = songs.len().min(TOP_SONGS);
    let before = 1 + if shown > 0 { 1 + shown } else { 0 };
    list(version, 0.0, before + page.sections.len(), move |i| {
        if i == 0 {
            let words = vec![at(24.0, 20.0, 24.0, 0.0, centered(page.name.as_str(), DISPLAY_SMALL, colors.on_surface))];
            let top = Header { cover: cover(&page.artwork_url), size: 200.0, radius: RADIUS_FULL, icon: 56.0, words, play: artist::ARTIST_PLAY, shuffle: artist::ARTIST_SHUFFLE };
            return header(top, &songs, &colors);
        }
        if i >= before {
            return carousel(&page.sections[i - before], &colors);
        }
        if i == 1 {
            return at(20.0, 0.0, 0.0, 4.0, text(artist::ARTIST_TOP_SONGS, TITLE_LARGE, colors.on_surface)).fill_width();
        }
        let track = &songs[i - 2];
        in_list(song_row(&songs, i - 2, track.album.as_ref().map_or_else(|| track.artist_names(), |a| a.title.clone()), &colors))
    })
}

fn carousel(section: &HomeSection, colors: &Colors) -> View<Message> {
    let mut play = |track: &sources::Track| Message::PlayAll { tracks: [track.clone()].into(), index: 0, shuffle: false };
    let cards = section.items.iter().map(|item| card(item, &mut play, |album| album.year.map(|y| y.to_string().into()), colors)).collect();
    let title = at(20.0, 0.0, 0.0, 0.0, text(section.title.as_str(), TITLE_LARGE, colors.on_surface));
    column(vec![title, strip(cards).gap(14.0).padding(20.0, 12.0)]).fill_width().edges(0.0, 20.0, 0.0, 0.0)
}

/// A page that isn't there yet.
pub fn placeholder(title: &str, can_go_back: bool, colors: &Colors) -> View<Message> {
    let words = text(app::PLACEHOLDER_COMING, PLAIN, colors.on_surface_variant);
    column(vec![top_bar(title, can_go_back, colors), at(20.0, 16.0, 20.0, 0.0, words)])
}

/// `QueueView`.
pub fn queue(tracks: &Arc<[sources::Track]>, current: Option<usize>, version: u64, colors: &Colors) -> View<Message> {
    if tracks.is_empty() {
        return at(16.0, 16.0, 16.0, 16.0, text(np::NP_QUEUE_EMPTY, PLAIN, colors.on_surface_variant));
    }
    let (count, colors, tracks) = (tracks.len(), *colors, tracks.clone());
    let title = at(12.0, 8.0, 12.0, 8.0, text(np::NP_UP_NEXT, TITLE_MEDIUM, colors.on_surface));
    let item = move |i: usize| {
        let track = &tracks[i];
        // A song can be in the queue more than once.
        let key = key_of((&track.id, tracks[..i].iter().filter(|other| other.id == track.id).count()));
        let mut trailing: Vec<_> = (current == Some(i)).then(|| icon(icons::GRAPHIC_EQ, 24.0, colors.accent)).into_iter().collect();
        trailing.push(IconButton::new(icons::CLOSE, np::NP_REMOVE, colors.on_surface, Message::RemoveFromQueue(i)).size(36.0, 18.0).bare().view());
        trailing.push(drag_handle(0..count, &colors, |from, to| Message::MoveInQueue { from, to }, Message::QueueMoved));
        media_row(track.title.as_str().into(), Some(track.artist_names().into()), cover(&track.artwork_url), None, trailing, &colors, Message::SkipTo(i)).key(key)
    };
    let lazy = Lazy { version, gap: 0.0, end: 16.0, bar: Some(0.0), count: Rc::new(move |_| count), row: Rc::new(move |_, i| item(i)) };
    column(vec![title, View::new(Kind::Lazy(lazy)).fill()])
}

/// `OfflineHomeList`: saved playlists and songs.
pub fn offline_home(state: &OfflineHome, offered: Option<Period>, version: u64, colors: &Colors) -> View<Message> {
    let (lists, recent, colors) = (state.playlists.clone(), state.recent.clone(), *colors);
    let first = 1 + if lists.is_empty() && recent.is_empty() { 1 } else { 0 } + if lists.is_empty() { 0 } else { 1 + lists.len() };
    list(version, 0.0, first + if recent.is_empty() { 0 } else { 1 + recent.len() }, move |i| {
        let label = |words| row(vec![text(words, TITLE_MEDIUM, colors.on_surface)]).padding(20.0, 12.0);
        if i == 0 {
            return top(12.0, &offered, &colors).padding(8.0, 0.0);
        }
        if i >= first {
            return if i == first { label(h::HOME_RECENT_SAVED) } else { in_list(song_row(&recent, i - first - 1, recent[i - first - 1].artist_names(), &colors)) };
        }
        match (i, lists.is_empty()) {
            (_, true) => row(vec![text(h::HOME_OFFLINE_EMPTY, PLAIN, colors.on_surface_variant)]).padding(24.0, 16.0),
            (1, _) => label(h::HOME_SAVED_PLAYLISTS),
            _ => {
                let playlist = &lists[i - 2];
                let art = artwork(playlist.artwork.first().map(|url| url.as_str().into()), 12.0, 24.0).size(48.0, 48.0);
                in_list(list_item(playlist.name.as_str().into(), None, Some(art), Vec::new(), &colors, Message::Open(Destination::Own(playlist.id.as_str().into()))))
            }
        }
    })
}

/// `OfflineBanner` and `StoragePausedBanner`, above the player bar.
pub fn notices(offline: bool, out_of_space: bool, colors: &Colors) -> Option<View<Message>> {
    let pill = |glyph, words| {
        let content = vec![icon(glyph, 18.0, colors.on_surface), text(words, LABEL_LARGE, colors.on_surface)];
        row(content).padding(16.0, 10.0).gap(8.0).cross(Align::Center).glass(RADIUS_LARGE, false)
    };
    let mut pills = Vec::new();
    pills.extend(offline.then(|| pill(icons::CLOUD_OFF, app::OFFLINE_BANNER)));
    pills.extend(out_of_space.then(|| pill(icons::STORAGE, app::STORAGE_PAUSED_BANNER)));
    let place = Overlay { left: Some(0.0), right: Some(0.0), bottom: Some(112.0), top: None };
    (!pills.is_empty()).then(|| column(pills).gap(8.0).cross(Align::Center).overlay(place))
}

/// `PlaybackErrorBanner`: over everything, 48 dp from the top.
pub fn error_banner(title: &str, colors: &Colors) -> View<Message> {
    let pill = row(vec![centered(fill(np::NP_FAILED, &[&title]), BODY_MEDIUM, colors.on_surface).announced()]).max_width(480.0).padding(20.0, 12.0).glass(RADIUS_FULL, false);
    let fade = Spec::Spring { damping: 1.0, stiffness: 400.0 };
    let pill = pill.appear(How::Fade, fade, fade).key(1);
    column(vec![pill]).cross(Align::Center).overlay(Overlay { left: Some(0.0), right: Some(0.0), top: Some(48.0), bottom: None })
}

/// `GlassTitleBar`.
pub fn title_bar(maximized: bool, colors: &Colors) -> View<Message> {
    let name = row(vec![text(app::APP_NAME, LABEL_LARGE, colors.on_surface_variant)]).weight(1.0).fill_height().cross(Align::Center).edges(20.0, 0.0, 0.0, 0.0);
    let small = |glyph, name, size, message| IconButton::new(glyph, name, colors.on_surface, message).size(40.0, size).bare().view();
    let (glyph, label) = if maximized { (icons::FILTER_NONE, app::WINDOW_RESTORE) } else { (icons::CROP_SQUARE, app::WINDOW_MAXIMIZE) };
    row(vec![
        name.moves_window(),
        small(icons::REMOVE, app::WINDOW_MINIMIZE, 18.0, Message::Minimize),
        small(glyph, label, 16.0, Message::ToggleMaximize),
        small(icons::CLOSE, app::WINDOW_CLOSE, 18.0, Message::Close),
    ])
    .fill_width()
    .height(TITLE_BAR)
    .cross(Align::Center)
    .edges(0.0, 0.0, 6.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn texts_take_their_values() {
        assert_eq!(fill("No results for \"%1$s\"", &[&"50%"]), "No results for \"50%\"");
        assert_eq!(fill("%1$d songs of %2$d", &[&3, &12]), "3 songs of 12");
    }
}
