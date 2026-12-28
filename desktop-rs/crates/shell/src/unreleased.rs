// SPDX-License-Identifier: AGPL-3.0-or-later
//! `UnreleasedScreen` and `UnreleasedArtistScreen`: the catalogues of the community trackers.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use blossom_sources::Track;
use blossom_sources::trackers::{ArtistCatalog, TrackerArtist, TrackerSong, curated};
use blossom_ui::components::{IconButton, button, chip, list_entry, list_item, text_field};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, HEADLINE_LARGE, HEADLINE_MEDIUM, LABEL_LARGE, LABEL_MEDIUM, PLAIN, TITLE_MEDIUM};
use blossom_ui::theme::Colors;
use blossom_ui::view::{Align, View, artwork, column, icon, lines, row, spinner, sideways, text};

use crate::import::time;
use crate::model::{Destination, Load, Message, Sheet, Sorted, Unreleased};
use crate::screens::{at, cover, fill, in_list, list, top_bar};
use crate::strings::unreleased as s;

/// Artists of the page: the ready-made ones and the others.
#[derive(Clone, Default)]
pub struct Artists {
    /// None while they load.
    pub all: Option<Rc<[TrackerArtist]>>,
    pub query: Rc<str>,
}

/// The names fans use.
pub fn display_name(artist: &str) -> &str {
    if artist == "Kanye West" { "Ye" } else { artist }
}

fn song_count(count: usize) -> String {
    fill(if count == 1 { s::UNR_SONGS_ONE } else { s::UNR_SONGS_OTHER }, &[&count])
}

fn search_field(query: &Rc<str>, hint: &str, change: fn(String) -> Message, colors: &Colors) -> View<Message> {
    let field = text_field(query.clone(), hint.into(), icons::SEARCH, None, colors, change, None);
    row(vec![field.weight(1.0)]).fill_width().edges(0.0, 12.0, 0.0, 0.0)
}

pub fn artists(page: &Artists, version: u64, colors: &Colors) -> View<Message> {
    enum Row {
        Label(String),
        Artist(usize, bool),
        Loading,
    }
    let query = page.query.trim().to_lowercase();
    let mut rows = Vec::new();
    match &page.all {
        None => rows.push(Row::Loading),
        Some(all) => {
            let ready: HashSet<String> = curated().into_iter().map(|artist| artist.name).collect();
            let found = |artist: &TrackerArtist| query.is_empty() || artist.name.to_lowercase().contains(&query) || (artist.name == "Kanye West" && "ye".starts_with(&query));
            let (made, rest): (Vec<usize>, Vec<usize>) = (0..all.len()).filter(|&i| found(&all[i])).partition(|&i| ready.contains(&all[i].name));
            if !made.is_empty() {
                rows.push(Row::Label(s::UNR_PREMADE.into()));
            }
            rows.extend(made.into_iter().map(|i| Row::Artist(i, true)));
            if !rest.is_empty() {
                rows.push(Row::Label(format!("{} ({})", s::UNR_ALL_ARTISTS, rest.len())));
            }
            rows.extend(rest.into_iter().map(|i| Row::Artist(i, false)));
        }
    }
    let (page, page_colors) = (page.clone(), *colors);
    let list = list(version, 0.0, 1 + rows.len(), move |i| {
        let colors = &page_colors;
        let Some(i) = i.checked_sub(1) else {
            let head = vec![
                text(s::UNR_TITLE, HEADLINE_LARGE, colors.on_surface),
                lines(s::UNR_SUBTITLE, BODY_MEDIUM, colors.on_surface_variant, 4),
                search_field(&page.query, s::UNR_SEARCH_ARTISTS, |text| Message::Unreleased(Unreleased::Artists(text)), colors),
            ];
            return column(head).fill_width().padding(20.0, 8.0);
        };
        match &rows[i] {
            Row::Loading => row(vec![spinner(colors.accent)]).fill_width().padding(40.0, 32.0).main(Align::Center),
            Row::Label(label) => at(20.0, 8.0, 20.0, 8.0, text(label.as_str(), LABEL_LARGE, colors.on_surface_variant)),
            Row::Artist(i, ready) => {
                let name = page.all.as_ref().expect("they are there")[*i].name.as_str();
                let open = Message::Open(Destination::UnreleasedArtist(name.into()));
                in_list(if *ready {
                    let shown = display_name(name);
                    let about = (shown != name).then(|| name.into());
                    let glyph = icon(icons::LIBRARY_ADD, 28.0, colors.accent);
                    list_item(fill(s::UNR_ALL_OF, &[&shown]).into(), about, Some(glyph), Vec::new(), colors, open)
                } else {
                    list_item(name.into(), None, None, Vec::new(), colors, open)
                })
            }
        }
    });
    column(vec![top_bar("", true, colors), list.weight(1.0)]).fill()
}

/// How the songs of an artist are looked at.
#[derive(Clone)]
pub struct Options {
    /// Snippets and partial songs too, from the settings.
    pub show_all: bool,
    pub by_album: bool,
    pub query: Rc<str>,
    pub sort: Sorted,
    pub hide_edits: bool,
    /// The albums that are open.
    pub open: HashSet<Rc<str>>,
}

impl Default for Options {
    fn default() -> Self {
        Self { show_all: false, by_album: true, query: "".into(), sort: Sorted::Tracker, hide_edits: false, open: HashSet::new() }
    }
}

/// The page of an artist.
#[derive(Clone)]
pub struct Catalog {
    pub artist: Rc<str>,
    pub songs: Load<Rc<ArtistCatalog>>,
    pub options: Options,
    pub shown: Rc<Shown>,
}

/// A song by its album and its place there.
type Place = (usize, usize);

enum Row {
    /// An album with the songs of it that are shown.
    Album { era: usize, songs: Vec<usize>, open: bool },
    /// And its place in what plays, if it can.
    Song(Place, Option<usize>),
}

/// What there is to see of a catalogue; made anew when that changes, not with every look at it.
#[derive(Default)]
pub struct Shown {
    rows: Vec<Row>,
    songs: usize,
    albums: usize,
    /// What plays: the visible songs in the order shown.
    pub tracks: Arc<[Track]>,
}

/// `visibleEras`: the songs to show of each album that has any.
fn visible(catalog: &ArtistCatalog, options: &Options) -> Vec<(usize, Vec<usize>)> {
    let query = options.query.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&query);
    let songs = |(i, era): (usize, &blossom_sources::trackers::Era)| {
        let whole = query.is_empty() || has(&era.name);
        let fits = |song: &TrackerSong| {
            (options.show_all || (song.is_full() && song.track_id().is_some())) && !(options.hide_edits && song.edit) && (whole || has(&song.title) || song.credits.as_deref().is_some_and(has))
        };
        let songs: Vec<usize> = (0..era.songs.len()).filter(|&i| fits(&era.songs[i])).collect();
        (!songs.is_empty()).then_some((i, songs))
    };
    catalog.eras.iter().enumerate().filter_map(songs).collect()
}

impl Shown {
    pub fn new(catalog: &ArtistCatalog, options: &Options) -> Self {
        let eras = visible(catalog, options);
        let song = |(era, song): Place| &catalog.eras[era].songs[song];
        let mut places: Vec<Place> = eras.iter().flat_map(|(era, songs)| songs.iter().map(|song| (*era, *song))).collect();
        if !options.by_album {
            match options.sort {
                Sorted::Tracker => {}
                Sorted::Name => places.sort_by_cached_key(|&place| song(place).title.to_lowercase()),
                Sorted::Longest => places.sort_by_key(|&place| Reverse(song(place).duration_ms)),
            }
        }
        let mut tracks = Vec::new();
        let mut plays = |place: Place| {
            let track = song(place).track()?;
            tracks.push(track);
            Some(tracks.len() - 1)
        };
        let mut rows = Vec::new();
        let (count, albums) = (places.len(), eras.len());
        if options.by_album {
            for (era, songs) in eras {
                let open = !options.query.trim().is_empty() || options.open.contains(catalog.eras[era].name.as_str());
                let inside: Vec<Row> = songs.iter().map(|&song| Row::Song((era, song), plays((era, song)))).collect();
                rows.push(Row::Album { era, songs, open });
                rows.extend(inside.into_iter().filter(|_| open));
            }
        } else {
            rows.extend(places.into_iter().map(|place| Row::Song(place, plays(place))));
        }
        Self { rows, songs: count, albums, tracks: tracks.into() }
    }
}

pub fn artist(page: &Catalog, version: u64, colors: &Colors) -> View<Message> {
    let wait = |children| column(children).fill_width().padding(32.0, 32.0).gap(12.0).cross(Align::Center);
    let quiet = |words| lines(words, PLAIN, colors.on_surface_variant, 4);
    let content = match &page.songs {
        Load::Loading => wait(vec![spinner(colors.accent), quiet(s::UNR_LOADING)]),
        Load::Failed => wait(vec![quiet(s::UNR_FAILED), button(s::UNR_RETRY, None, false, true, colors, Message::Retry)]),
        Load::Ready(catalog) => {
            let (page, catalog, colors) = (page.clone(), catalog.clone(), *colors);
            let count = 1 + page.shown.rows.len();
            let row = move |i: usize| match i.checked_sub(1) {
                None => header(&page, &colors),
                Some(i) => in_list(match &page.shown.rows[i] {
                    Row::Album { era, songs, open } => album_row(&catalog, *era, songs, *open, &colors),
                    Row::Song(place, plays) => song_row(&page, &catalog.eras[place.0].songs[place.1], *plays, &colors),
                }),
            };
            list(version, 0.0, count, row).weight(1.0)
        }
    };
    column(vec![top_bar("", true, colors), content]).fill()
}

fn header(page: &Catalog, colors: &Colors) -> View<Message> {
    let (options, shown) = (&page.options, &page.shown);
    let change = Message::Unreleased;
    let name = fill(s::UNR_ALL_OF, &[&display_name(&page.artist)]);
    let any = !shown.tracks.is_empty();
    let play = |shuffle| Message::PlayAll { tracks: shown.tracks.clone(), index: 0, shuffle };
    let typed = options.query.trim();
    let saved = if typed.is_empty() { name.clone() } else { format!("{name} · {typed}") };
    let buttons = vec![
        button(s::UNR_PLAY, Some(icons::PLAY_ARROW), true, any, colors, play(false)),
        button(s::UNR_SHUFFLE, Some(icons::SHUFFLE), false, any, colors, play(true)),
        button(s::UNR_SAVE_PLAYLIST, Some(icons::LIBRARY_ADD), false, any, colors, Message::SaveAs { name: saved.into(), tracks: shown.tracks.clone() }),
        IconButton::new(icons::REFRESH, s::UNR_REFRESH, colors.on_surface, Message::Refresh).view(),
    ];
    let choice = |label, selected, to| chip(label, None, selected, colors, change(to));
    let mut chips = vec![choice(s::UNR_BY_ALBUM, options.by_album, Unreleased::ByAlbum(true)), choice(s::UNR_ALL_SONGS, !options.by_album, Unreleased::ByAlbum(false))];
    if !options.by_album {
        let sorts = [(Sorted::Tracker, s::UNR_SORT_TRACKER), (Sorted::Name, s::UNR_SORT_NAME), (Sorted::Longest, s::UNR_SORT_LONGEST)];
        chips.extend(sorts.map(|(sort, label)| choice(label, options.sort == sort, Unreleased::Sort(sort))));
    }
    chips.push(choice(s::UNR_NO_EDITS, options.hide_edits, Unreleased::HideEdits(!options.hide_edits)));
    let albums = fill(if shown.albums == 1 { s::UNR_ALBUMS_ONE } else { s::UNR_ALBUMS_OTHER }, &[&shown.albums]);
    let mut children = vec![
        lines(name, HEADLINE_MEDIUM, colors.on_surface, 4),
        text(format!("{} · {albums}", song_count(shown.songs)), LABEL_MEDIUM, colors.on_surface_variant),
        sideways(buttons).gap(8.0).cross(Align::Center).padding(0.0, 12.0),
        sideways(chips).gap(8.0),
        search_field(&options.query, s::UNR_SEARCH_SONGS, |text| Message::Unreleased(Unreleased::Songs(text)), colors),
    ];
    if !options.show_all {
        children.push(at(0.0, 8.0, 0.0, 0.0, lines(s::UNR_FULL_ONLY_HINT, BODY_SMALL, colors.on_surface_variant, 4)));
    }
    if shown.songs == 0 {
        children.push(at(0.0, 24.0, 0.0, 0.0, text(s::UNR_EMPTY, PLAIN, colors.on_surface_variant)));
    }
    column(children).fill_width().padding(20.0, 8.0)
}

fn album_row(catalog: &ArtistCatalog, era: usize, songs: &[usize], open: bool, colors: &Colors) -> View<Message> {
    let era = &catalog.eras[era];
    let art = artwork(cover(&era.artwork_url), 10.0, 24.0).size(56.0, 56.0);
    let tracks: Arc<[Track]> = songs.iter().filter_map(|&song| era.songs[song].track()).collect();
    let mut trailing = Vec::new();
    if !tracks.is_empty() {
        let play = Message::PlayAll { tracks, index: 0, shuffle: false };
        trailing.push(IconButton::new(icons::PLAY_ARROW, s::UNR_PLAY_ALBUM, colors.on_surface, play).size(36.0, 20.0).bare().view());
    }
    trailing.push(icon(if open { icons::EXPAND_LESS } else { icons::EXPAND_MORE }, 24.0, colors.on_surface_variant));
    let name: Rc<str> = era.name.as_str().into();
    list_item(name.clone(), Some(song_count(songs.len()).into()), Some(art), trailing, colors, Message::Unreleased(Unreleased::Toggle(name)))
}

fn song_row(page: &Catalog, song: &TrackerSong, plays: Option<usize>, colors: &Colors) -> View<Message> {
    let with_era = !page.options.by_album;
    let quality = song.quality.as_deref().filter(|quality| !quality.is_empty() && *quality != "Not Available");
    let about: Vec<&str> = [with_era.then_some(song.era.as_str()), Some(song.kind.as_str()).filter(|kind| !kind.is_empty()), quality].into_iter().flatten().collect();
    let art = artwork(cover(&song.era_artwork_url).filter(|_| with_era), 8.0, 24.0).size(48.0, 48.0);
    let mut trailing: Vec<View<Message>> = time(song.duration_ms, colors).into_iter().collect();
    if plays.is_some() {
        let more = Message::Show(Sheet::Song(Rc::new(song.clone())));
        trailing.push(IconButton::new(icons::MORE_VERT, s::UNR_MORE, colors.on_surface, more).size(36.0, 18.0).bare().view());
    }
    let item = list_entry(song.title.as_str().into(), Some(about.join(" · ").into()), Some(art), trailing, plays.is_none(), colors);
    match plays {
        Some(index) => item.on_click(Message::PlayAll { tracks: page.shown.tracks.clone(), index, shuffle: false }),
        None => item,
    }
}

/// The menu of a song.
pub(crate) fn song_menu(song: &TrackerSong, colors: &Colors, item: impl Fn(&str, Message) -> View<Message>) -> Vec<View<Message>> {
    let Some(track) = song.track() else { return Vec::new() };
    let mut children = vec![at(16.0, 8.0, 16.0, 8.0, text(song.title.as_str(), TITLE_MEDIUM, colors.on_surface)).fill_width()];
    let notes = [song.credits.clone(), song.notes.clone(), song.leak_date.as_ref().map(|date| format!("Leaked {date}"))];
    let note = |note: String| row(vec![lines(note, BODY_SMALL, colors.on_surface_variant, 6).weight(1.0)]).fill_width().padding(16.0, 2.0);
    children.extend(notes.into_iter().flatten().map(note));
    let tracks: Arc<[Track]> = [track.clone()].into();
    children.push(item(s::UNR_ADD_TO_PLAYLIST, Message::Show(Sheet::AddTo(tracks.clone()))));
    children.push(item(s::UNR_PLAY_NEXT, Message::PlayNext(track)));
    children.push(item(s::UNR_ADD_QUEUE, Message::Enqueue(tracks)));
    children
}

#[cfg(test)]
mod tests {
    use blossom_sources::trackers::Era;

    use super::*;

    fn song(title: &str, era: &str, kind: &str, ms: i64, edit: bool) -> TrackerSong {
        let links = vec![format!("https://pillows.su/f/{:0>32}", title.bytes().map(|byte| format!("{byte:x}")).collect::<String>().chars().take(32).collect::<String>())];
        TrackerSong { title: title.into(), artist: "Kanye West".into(), era: era.into(), kind: kind.into(), duration_ms: ms, links, edit, ..TrackerSong::default() }
    }

    /// The catalogue of the Kotlin test.
    fn sample() -> ArtistCatalog {
        let era = |name: &str, songs| Era { name: name.into(), songs, ..Era::default() };
        let (yandhi, donda, archive) = ("Yandhi [V1]", "DONDA [V1]", "Archive · So Help Me God");
        ArtistCatalog {
            artist: "Kanye West".into(),
            eras: vec![
                era(yandhi, vec![song("Bye Bye Baby", yandhi, "OG File", 201_000, false), song("Hurricane [V9]", yandhi, "Snippet", 201_000, false), song("Alien [V2]", yandhi, "OG File", 0, false)]),
                era(donda, vec![
                    song("Nitrous [V2]", donda, "OG File", 201_000, false),
                    song("Up From The Ashes", donda, "Full", 244_000, false),
                    song("Wolves [V3] [Yedit]", donda, "Full", 201_000, true),
                    TrackerSong { links: Vec::new(), ..song("Rumored Song", donda, "Rumored", 201_000, false) },
                ]),
                era(archive, vec![song("FML", archive, "Full", 255_000, false)]),
            ],
            fetched_at_ms: 0,
        }
    }

    fn titles(options: &Options) -> Vec<String> {
        Shown::new(&sample(), options).tracks.iter().map(|track| track.title.clone()).collect()
    }

    #[test]
    fn full_songs_only_by_default() {
        let plain = Options::default();
        assert_eq!(titles(&plain), ["Bye Bye Baby", "Alien [V2]", "Nitrous [V2]", "Up From The Ashes", "Wolves [V3] [Yedit]", "FML"]);
        assert_eq!(Shown::new(&sample(), &Options { show_all: true, ..plain.clone() }).songs, 8);
        assert_eq!(titles(&Options { query: "nitro".into(), ..plain.clone() }), ["Nitrous [V2]"]);
        let donda = Shown::new(&sample(), &Options { query: "donda".into(), ..plain.clone() });
        assert_eq!((donda.albums, donda.songs, donda.rows.len()), (1, 3, 4), "an album's name finds its songs, and they show");
        assert_eq!(titles(&Options { hide_edits: true, ..plain.clone() }).len(), 5);
        assert_eq!(titles(&Options { by_album: false, sort: Sorted::Longest, ..plain.clone() })[..2], ["FML", "Up From The Ashes"]);
        assert_eq!(titles(&Options { by_album: false, sort: Sorted::Name, ..plain })[0], "Alien [V2]");
    }

    #[test]
    fn an_album_shows_its_songs_once_it_is_open() {
        let closed = Shown::new(&sample(), &Options::default());
        assert_eq!((closed.rows.len(), closed.tracks.len()), (3, 6));
        let open = Shown::new(&sample(), &Options { open: ["DONDA [V1]".into()].into(), ..Options::default() });
        assert_eq!(open.rows.len(), 6);
        assert!(matches!(open.rows[2], Row::Song((1, 0), Some(2))));
    }
}
