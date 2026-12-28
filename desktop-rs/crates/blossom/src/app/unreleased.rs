// SPDX-License-Identifier: AGPL-3.0-or-later
//! The catalogues of the trackers: loaded when their page opens, and gone with it.

use std::rc::Rc;
use std::sync::Arc;

use blossom_shell::model::{Destination, Load, Unreleased};
use blossom_shell::unreleased::{Artists, Catalog, Options, Shown};
use blossom_sources::trackers::{ArtistCatalog, TrackerArtist};

use super::{App, Content, Event};
use crate::log;

pub(super) const SHOW_ALL: &str = "unreleased.showAll";

impl App {
    pub(super) fn shows_all_unreleased(&self) -> bool {
        self.preferences.get(SHOW_ALL) == Some("true")
    }

    pub(super) fn load_artists(&mut self) {
        self.pages.insert(Destination::Unreleased, Content::Artists(Artists::default()));
        self.version += 1;
        self.ask(|online| online.unreleased_artists(), Event::Unreleased);
    }

    pub(super) fn artists_loaded(&mut self, all: Vec<TrackerArtist>) {
        if let Some(Content::Artists(page)) = self.pages.get_mut(&Destination::Unreleased) {
            page.all = Some(all.into());
            self.version += 1;
        }
    }

    pub(super) fn load_catalog(&mut self, artist: &Rc<str>, refresh: bool) {
        let page = Destination::UnreleasedArtist(artist.clone());
        // What is there stays until there is something newer.
        if !matches!(self.pages.get(&page), Some(Content::Catalog(Catalog { songs: Load::Ready(_), .. }))) {
            let options = Options { show_all: self.shows_all_unreleased(), ..Options::default() };
            self.pages.insert(page, Content::Catalog(Catalog { artist: artist.clone(), songs: Load::Loading, options, shown: Rc::default() }));
        }
        self.version += 1;
        let name = artist.to_string();
        self.ask(
            move |online| {
                let found = online.unreleased_songs(&name, refresh);
                (name, found)
            },
            |(name, found)| Event::Catalog(name, found.map_err(|e| log::line(&format!("no catalogue: {e:?}"))).ok()),
        );
    }

    pub(super) fn catalog_loaded(&mut self, artist: &str, found: Option<ArtistCatalog>) {
        let Some(Content::Catalog(page)) = self.pages.get_mut(&Destination::UnreleasedArtist(artist.into())) else { return };
        match found {
            Some(catalog) => {
                page.shown = Rc::new(Shown::new(&catalog, &page.options));
                page.songs = Load::Ready(Rc::new(catalog));
            }
            None if matches!(page.songs, Load::Ready(_)) => {}
            None => page.songs = Load::Failed,
        }
        self.version += 1;
    }

    pub(super) fn refresh_catalog(&mut self) {
        if let Destination::UnreleasedArtist(artist) = self.navigator.current().clone() {
            self.load_catalog(&artist, true);
        }
    }

    pub(super) fn unreleased_changed(&mut self, change: Unreleased) {
        match self.pages.get_mut(self.navigator.current()) {
            Some(Content::Artists(page)) => {
                if let Unreleased::Artists(query) = change {
                    page.query = query.into();
                }
            }
            Some(Content::Catalog(page)) => {
                let options = &mut page.options;
                match change {
                    Unreleased::Artists(_) => return,
                    Unreleased::Songs(query) => options.query = query.into(),
                    Unreleased::ByAlbum(on) => options.by_album = on,
                    Unreleased::Sort(sort) => options.sort = sort,
                    Unreleased::HideEdits(on) => options.hide_edits = on,
                    Unreleased::Toggle(album) => {
                        if !options.open.remove(&album) {
                            options.open.insert(album);
                        }
                    }
                }
                if let Load::Ready(catalog) = &page.songs {
                    page.shown = Rc::new(Shown::new(catalog, &page.options));
                }
            }
            _ => return,
        }
        self.version += 1;
    }

    /// Makes a playlist of these songs and opens it.
    pub(super) fn save_as(&mut self, name: &str, tracks: &Arc<[blossom_sources::Track]>) {
        let Some(id) = self.change(|library| library.create_playlist(name, None, None)) else { return };
        self.add_to(&id, tracks);
        self.go(Destination::Own(id.into()));
    }
}

#[cfg(test)]
mod tests {
    use blossom_shell::model::{Message, Sorted};
    use blossom_sources::trackers::{Era, TrackerSong};

    use super::*;
    use crate::app::library::tests::app;

    #[test]
    fn a_catalogue_is_searched_sorted_and_kept_as_a_playlist() {
        let (mut app, _folder) = app("unreleased");
        app.message(Message::Open(Destination::Unreleased));
        app.view();
        app.artists_loaded(blossom_sources::trackers::curated());
        app.message(Message::Unreleased(Unreleased::Artists("ye".into())));
        app.view();
        app.message(Message::Open(Destination::UnreleasedArtist("Kanye West".into())));
        app.view();
        let song = |title: &str, ms| TrackerSong {
            title: title.into(),
            artist: "Kanye West".into(),
            era: "Yandhi".into(),
            kind: "Full".into(),
            duration_ms: ms,
            links: vec![format!("https://pillows.su/f/{ms:032x}")],
            ..TrackerSong::default()
        };
        let songs = vec![song("B", 1_000), song("A", 3_000)];
        let catalog = ArtistCatalog { artist: "Kanye West".into(), eras: vec![Era { name: "Yandhi".into(), songs, ..Era::default() }], fetched_at_ms: 0 };
        app.catalog_loaded("Kanye West", Some(catalog));
        app.catalog_loaded("Kanye West", None);
        app.message(Message::Unreleased(Unreleased::Toggle("Yandhi".into())));
        app.message(Message::Unreleased(Unreleased::ByAlbum(false)));
        app.message(Message::Unreleased(Unreleased::Sort(Sorted::Name)));
        app.view();
        let Some(Content::Catalog(page)) = app.pages.get(app.navigator.current()) else { panic!("no page") };
        let tracks = page.shown.tracks.clone();
        assert_eq!(tracks.iter().map(|track| track.title.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        app.message(Message::SaveAs { name: "All".into(), tracks });
        assert!(matches!(app.navigator.current(), Destination::Own(_)));
        let all = app.shelves.shown.playlists.clone().unwrap();
        assert_eq!((all[0].name.as_str(), all[0].count), ("All", 2));
    }
}
