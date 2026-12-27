// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PlaylistOrganization`: how someone has their playlists arranged. It is kept as JSON in a setting that syncs; IDs of
//! playlists that are gone stay in it and are ignored.

use serde::{Deserialize, Serialize};

use crate::Summary;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Sort {
    #[default]
    Oldest,
    Newest,
    Updated,
    Name,
    Size,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<String>,
}

/// A playlist is in one folder at most.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Organization {
    /// In the order they were pinned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Folder>,
    #[serde(skip_serializing_if = "is_default")]
    pub sort: Sort,
    #[serde(skip_serializing_if = "is_default")]
    pub grid: bool,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Organization {
    pub fn parse(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("plain values")
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.iter().any(|pinned| pinned == id)
    }

    pub fn toggle_pin(&mut self, id: &str) {
        if self.is_pinned(id) {
            self.pinned.retain(|pinned| pinned != id);
        } else {
            self.pinned.push(id.into());
        }
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    pub fn folder_of(&self, playlist: &str) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.playlists.iter().any(|id| id == playlist))
    }

    pub fn new_folder(&mut self, id: &str, name: &str) {
        self.folders.push(Folder { id: id.into(), name: name.trim().into(), playlists: Vec::new() });
    }

    pub fn rename_folder(&mut self, id: &str, name: &str) {
        if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) {
            folder.name = name.trim().into();
        }
    }

    pub fn delete_folder(&mut self, id: &str) {
        self.folders.retain(|folder| folder.id != id);
    }

    /// Into a folder and out of any other, or out of all.
    pub fn move_to(&mut self, playlist: &str, folder: Option<&str>) {
        for other in &mut self.folders {
            other.playlists.retain(|id| id != playlist);
            if Some(other.id.as_str()) == folder {
                other.playlists.push(playlist.into());
            }
        }
    }

    /// The playlist was deleted.
    pub fn forget(&mut self, playlist: &str) {
        self.pinned.retain(|id| id != playlist);
        self.move_to(playlist, None);
    }
}

/// What the page of the playlists shows, by their places in the list it was made from: pinned ones, folders with what is
/// in them, and the rest, each in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub pinned: Vec<usize>,
    /// The folder's place among the folders, and its playlists.
    pub folders: Vec<(usize, Vec<usize>)>,
    pub rest: Vec<usize>,
}

/// A search looks through all playlists, whatever folder they are in, and through the names of the folders.
pub fn arrange(all: &[Summary], organization: &Organization, query: &str) -> Shelf {
    let mut sorted: Vec<usize> = (0..all.len()).collect();
    match organization.sort {
        Sort::Oldest => sorted.sort_by_key(|&i| all[i].created_at),
        Sort::Newest => sorted.sort_by_key(|&i| -all[i].created_at),
        Sort::Updated => sorted.sort_by_key(|&i| -all[i].updated_at),
        Sort::Name => sorted.sort_by_cached_key(|&i| all[i].name.to_lowercase()),
        Sort::Size => sorted.sort_by_key(|&i| std::cmp::Reverse(all[i].count)),
    }
    let query = query.trim().to_lowercase();
    let found = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let inside = |folder: &Folder| sorted.iter().copied().filter(|&i| folder.playlists.contains(&all[i].id)).collect();
    let loose = |i: usize| !organization.is_pinned(&all[i].id) && (!query.is_empty() || organization.folder_of(&all[i].id).is_none());
    Shelf {
        pinned: organization.pinned.iter().filter_map(|id| all.iter().position(|p| p.id == *id)).filter(|&i| found(&all[i].name)).collect(),
        folders: organization.folders.iter().enumerate().filter(|(_, folder)| found(&folder.name)).map(|(i, folder)| (i, inside(folder))).collect(),
        rest: sorted.iter().copied().filter(|&i| loose(i) && found(&all[i].name)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Summary> {
        let list = |id: &str, name: &str, count, created_at, updated_at| Summary { id: id.into(), name: name.into(), count, artwork: Vec::new(), origin: None, created_at, updated_at };
        vec![list("a", "Chill", 10, 1, 50), list("b", "anthems", 30, 2, 10), list("c", "Drive", 5, 3, 99), list("d", "Gym", 20, 4, 20)]
    }

    fn ids(places: &[usize]) -> String {
        places.iter().map(|&i| all()[i].id.clone()).collect()
    }

    #[test]
    fn playlists_are_sorted() {
        for (sort, order) in [(Sort::Oldest, "abcd"), (Sort::Newest, "dcba"), (Sort::Updated, "cadb"), (Sort::Name, "bacd"), (Sort::Size, "bdac")] {
            assert_eq!(ids(&arrange(&all(), &Organization { sort, ..Default::default() }, "").rest), order, "{sort:?}");
        }
    }

    #[test]
    fn pinned_ones_come_first_and_folders_hold_their_own() {
        let mut org = Organization::default();
        org.toggle_pin("d");
        org.toggle_pin("b");
        org.new_folder("f1", " Moods ");
        org.move_to("a", Some("f1"));
        org.move_to("c", Some("f1"));
        let shelf = arrange(&all(), &org, "");
        assert_eq!((ids(&shelf.pinned).as_str(), ids(&shelf.folders[0].1).as_str(), ids(&shelf.rest).as_str()), ("db", "ac", ""));
        let before = org.clone();
        org.toggle_pin("x");
        org.toggle_pin("x");
        assert_eq!(org, before);
        assert_eq!(org.folders[0].name, "Moods");
    }

    #[test]
    fn playlists_move_between_folders_and_out_of_deleted_ones() {
        let mut org = Organization::default();
        org.new_folder("f1", "One");
        org.new_folder("f2", "Two");
        org.move_to("a", Some("f1"));
        org.move_to("a", Some("f2"));
        assert_eq!(org.folder_of("a").unwrap().id, "f2");
        assert!(org.folders[0].playlists.is_empty());
        let mut out = org.clone();
        out.move_to("a", None);
        assert_eq!(out.folder_of("a"), None);
        org.delete_folder("f2");
        org.rename_folder("f1", "Renamed");
        assert_eq!(ids(&arrange(&all(), &org, "").rest), "abcd");
        assert_eq!(org.folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Renamed"]);
    }

    #[test]
    fn a_search_finds_playlists_in_folders_too() {
        let mut org = Organization::default();
        org.new_folder("f1", "Moods");
        org.move_to("a", Some("f1"));
        org.toggle_pin("c");
        let shelf = arrange(&all(), &org, "  dRi ");
        assert_eq!((ids(&shelf.pinned).as_str(), shelf.rest.len()), ("c", 0));
        assert_eq!(ids(&arrange(&all(), &org, "chill").rest), "a");
        assert_eq!(arrange(&all(), &org, "moo").folders, [(0, vec![0])]);
    }

    #[test]
    fn it_reads_back_and_forgets_deleted_playlists() {
        let mut org = Organization { sort: Sort::Name, grid: true, ..Default::default() };
        org.toggle_pin("gone");
        org.new_folder("f1", "F");
        org.move_to("gone", Some("f1"));
        assert!(arrange(&all(), &org, "").pinned.is_empty());
        assert_eq!(org.encode(), r#"{"pinned":["gone"],"folders":[{"id":"f1","name":"F","playlists":["gone"]}],"sort":"NAME","grid":true}"#);
        assert_eq!(Organization::parse(&org.encode()), Some(org.clone()));
        assert_eq!((Organization::parse("not json"), Organization::parse(r#"{"new":1}"#)), (None, Some(Organization::default())));
        org.forget("gone");
        assert!(org.pinned.is_empty() && org.folders[0].playlists.is_empty());
    }
}
