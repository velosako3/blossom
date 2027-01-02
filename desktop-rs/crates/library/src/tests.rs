// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cases of `core/database`'s Kotlin tests.

use std::sync::atomic::Ordering::Relaxed;

use rusqlite::Connection;

use crate::op::{EntryStatus, Envelope, Hlc, Operation, PlayEvent};
use crate::testing::{Device, Dice, device, entry, track};
use crate::{Library, LyricsCache, NewEntry, project};

fn play(n: usize, started_at: i64) -> PlayEvent {
    PlayEvent { id: crate::new_id(), track: track(n), started_at, played_ms: 31_000, counted: true, device_id: "d".into() }
}

fn ids(library: &Library, playlist: &str) -> Vec<String> {
    library.playlist(playlist).unwrap().unwrap().entries.into_iter().map(|e| e.id).collect()
}

#[test]
fn songs_are_added_moved_and_removed() {
    let mut a = device("A", 0).library;
    let id = a.create_playlist("Gym", None, None).unwrap();
    let e = a.add_entries(&id, vec![entry(1), entry(2), entry(3)], None).unwrap();
    assert_eq!(ids(&a, &id), e);
    a.move_entry(&id, &e[2], 0).unwrap();
    assert_eq!(ids(&a, &id), [&*e[2], &*e[0], &*e[1]]);
    a.remove_entry(&id, &e[2]).unwrap();
    assert_eq!(ids(&a, &id), e[..2]);
    let middle = a.add_entries(&id, vec![entry(4), entry(5)], Some(1)).unwrap();
    assert_eq!(ids(&a, &id), [&*e[0], &*middle[0], &*middle[1], &*e[1]]);
    let summary = &a.playlists().unwrap()[0];
    assert_eq!((summary.name.as_str(), summary.count), ("Gym", 4));
}

fn added(playlist: &str, entry: &str, n: usize) -> Operation {
    let (playlist_id, entry_id) = (playlist.into(), entry.into());
    Operation::EntryAdded { playlist_id, entry_id, track: Some(track(n)), status: EntryStatus::Matched, source_title: "t".into(), source_artist: "a".into(), position: "V".into(), match_confidence: None }
}

fn envelope(id: &str, wall_ms: i64, device: &str, seq: i64, op: Operation) -> Envelope {
    Envelope { op_id: id.into(), hlc: Hlc { wall_ms, counter: 0, device_id: device.into() }, device_id: device.into(), seq, op }
}

#[test]
fn there_is_room_around_equal_keys() {
    let mut a = device("A", 0).library;
    let id = a.create_playlist("P", None, None).unwrap();
    a.receive(vec![envelope("x1", 5, "B", 1, added(&id, "ea", 1)), envelope("x2", 5, "C", 1, added(&id, "eb", 2))]).unwrap();
    a.add_entries(&id, vec![entry(3)], Some(1)).unwrap();
    a.move_entry(&id, "eb", 0).unwrap();
    a.move_entry(&id, "ea", 1).unwrap();
    let mut order = ids(&a, &id);
    order.sort();
    order.dedup();
    assert_eq!(order.len(), 3);
}

#[test]
fn likes_go_by_what_is_stored() {
    let mut a = device("A", 0).library;
    assert!(a.toggle_like(&track(9)).unwrap() && a.is_liked(&track(9).id).unwrap());
    assert!(!a.toggle_like(&track(9)).unwrap() && !a.is_liked(&track(9).id).unwrap());
    a.like(track(1)).unwrap();
    a.like(track(2)).unwrap();
    assert_eq!(a.liked().unwrap().len(), 2);
    a.unlike(&track(1).id).unwrap();
    assert_eq!(a.liked().unwrap(), [track(2)]);
}

#[test]
fn a_playlist_is_renamed_described_and_deleted() {
    let mut a = device("A", 0).library;
    let id = a.create_playlist("Old", None, None).unwrap();
    a.rename_playlist(&id, "New").unwrap();
    a.set_description(&id, Some("desc".into())).unwrap();
    let list = a.playlist(&id).unwrap().unwrap();
    assert_eq!((list.name.as_str(), list.description.as_deref()), ("New", Some("desc")));
    a.delete_playlist(&id).unwrap();
    assert!(a.playlist(&id).unwrap().is_none() && a.playlists().unwrap().is_empty());
}

#[test]
fn a_length_learnt_later_shows_in_lists_unless_it_was_known() {
    let mut a = device("A", 0).library;
    let mut unknown = track(1);
    unknown.duration_ms = 0;
    a.like(unknown.clone()).unwrap();
    let id = a.create_playlist("Leaks", None, None).unwrap();
    a.add_entries(&id, vec![NewEntry::from(unknown.clone())], None).unwrap();
    a.remember_length(&unknown.id, 201_000).unwrap();
    assert_eq!(a.liked().unwrap()[0].duration_ms, 201_000);
    assert_eq!(a.playlist(&id).unwrap().unwrap().entries[0].track.as_ref().unwrap().duration_ms, 201_000);
    a.unlike(&unknown.id).unwrap();
    a.like(track(2)).unwrap();
    a.remember_length(&track(2).id, 1_000).unwrap();
    assert_eq!(a.liked().unwrap()[0].duration_ms, 180_000);
}

#[test]
fn only_an_unbroken_run_of_operations_is_taken() {
    let mut a = device("A", 0).library;
    let op = |seq, device: &str| envelope(&format!("{device}-{seq}"), 10 + seq, device, seq, Operation::PlaylistDeleted { playlist_id: "p".into() });
    let taken = |found: Vec<Envelope>| found.into_iter().map(|op| op.seq).collect::<Vec<_>>();
    assert_eq!(a.receive(vec![op(4, "B"), op(1, "B"), op(2, "B"), op(2, "B")]).unwrap(), 2);
    assert_eq!(taken(a.operations_since("B", 0).unwrap()), [1, 2]);
    assert_eq!(a.receive(vec![op(3, "B"), op(4, "B"), op(1, "B")]).unwrap(), 2);
    assert_eq!(a.receive(vec![op(1, "A")]).unwrap(), 0, "nobody else writes this device's history");
    assert_eq!(a.known_devices().unwrap(), [("B".into(), 4)].into());
    // More than are taken in at once, with a gap in the second lot.
    assert_eq!(a.receive((1..700).filter(|seq| *seq != 400).map(|seq| op(seq, "C")).collect()).unwrap(), 399);
    for i in 0..5 {
        a.rename_playlist("p", &format!("n{i}")).unwrap();
    }
    let since = a.operations_since("A", 2).unwrap();
    assert_eq!(since[0].op, Operation::PlaylistRenamed { playlist_id: "p".into(), name: "n2".into() });
    assert_eq!(taken(since), [3, 4, 5]);
}

/// A playlist's ID, name, description and entries.
type List = (String, String, Option<String>, Vec<String>);

/// Everything that has to be the same in the end: playlists, likes and how many plays.
fn outcome<'a>(operations: impl IntoIterator<Item = &'a Envelope>) -> (Vec<List>, Vec<String>, usize) {
    let library = Library::with(Connection::open_in_memory().unwrap(), "X", || 0).unwrap();
    for operation in operations {
        project::apply(&library.db, operation).unwrap();
    }
    let lists = library.playlists().unwrap().into_iter().map(|p| library.playlist(&p.id).unwrap().unwrap());
    let mut lists: Vec<_> = lists.map(|p| (p.id, p.name, p.description, p.entries.into_iter().map(|e| e.id).collect())).collect();
    lists.sort();
    let mut liked: Vec<String> = library.liked().unwrap().iter().map(|t| t.id.as_str().into()).collect();
    liked.sort();
    (lists, liked, library.plays(0, i64::MAX).unwrap().len())
}

#[test]
fn three_devices_come_to_the_same_whatever_the_order() {
    let mut devices = [device("A", -7_200_000), device("B", 0), device("C", 300_000)];
    let shared: Vec<String> = (0..3).map(|i| devices[0].library.create_playlist(&format!("Shared {i}"), None, None).unwrap()).collect();
    for id in &shared {
        devices[0].library.add_entries(id, (1..5).map(entry).collect(), None).unwrap();
    }
    let seed = devices[0].library.operations().unwrap();
    for device in &mut devices[1..] {
        assert_eq!(device.library.receive(seed.clone()).unwrap(), seed.len());
    }
    let mut dice = Dice(42);
    let mut n = 100;
    for round in 0..200 {
        for (i, Device { library, clock }) in devices.iter_mut().enumerate() {
            clock.fetch_add(1 + dice.below(49) as i64, Relaxed);
            let id = &shared[dice.below(3)];
            let entries = library.playlist(id).unwrap().map(|p| p.entries).unwrap_or_default();
            let some = (!entries.is_empty()).then(|| entries[dice.below(entries.len().max(1))].id.clone());
            match dice.below(9) {
                0 => library.rename_playlist(id, &format!("{i}-{round}")).unwrap(),
                1 => library.set_description(id, (dice.below(2) == 0).then(|| format!("d{i}{round}"))).unwrap(),
                2 | 3 => {
                    n += 1;
                    library.add_entries(id, vec![entry(n)], Some(dice.below(entries.len() + 1))).unwrap();
                }
                4 => _ = some.map(|e| library.move_entry(id, &e, dice.below(entries.len())).unwrap()),
                5 => _ = some.map(|e| library.remove_entry(id, &e).unwrap()),
                6 => library.like(track(dice.below(20))).unwrap(),
                7 => library.unlike(&track(dice.below(20)).id).unwrap(),
                _ => library.record_play(play(dice.below(20), 1_800_000_000_000 + round)).unwrap(),
            }
            if round == 150 && i == 2 {
                library.delete_playlist(&shared[2]).unwrap();
            }
        }
    }
    let mut all: Vec<Envelope> = devices.iter().flat_map(|d| d.library.operations().unwrap()).collect();
    all.sort_by(|a, b| a.hlc.cmp(&b.hlc));
    all.dedup_by(|a, b| a.op_id == b.op_id);
    let in_order = outcome(&all);
    assert_eq!(outcome(all.iter().rev().chain(&all[..50])), in_order);
    let mut twice: Vec<&Envelope> = all.iter().chain(&all).collect();
    for i in (1..twice.len()).rev() {
        twice.swap(i, dice.below(i + 1));
    }
    assert_eq!(outcome(twice), in_order);
    assert!(in_order.0.iter().all(|p| p.0 != shared[2]), "a deleted playlist stays deleted");
    assert!(in_order.0.iter().map(|p| p.3.len()).sum::<usize>() > 20 && in_order.2 > 20);
}

#[test]
fn deletion_wins_and_the_last_name_counts() {
    let created = envelope("1", 1, "A", 1, Operation::PlaylistCreated { playlist_id: "p".into(), name: "P".into(), description: None, origin: None });
    let named = |id, wall, device, name: &str| envelope(id, wall, device, wall, Operation::PlaylistRenamed { playlist_id: "p".into(), name: name.into() });
    let deleted = [created.clone(), envelope("2", 10, "A", 2, Operation::PlaylistDeleted { playlist_id: "p".into() }), envelope("3", 12, "B", 1, added("p", "e", 1))];
    assert!(outcome(&deleted).0.is_empty() && outcome(deleted.iter().rev()).0.is_empty());
    let renamed = [created.clone(), named("2", 5, "A", "Gym"), named("3", 7, "B", "Gym 2")];
    assert!(outcome(&renamed).0[0].1 == "Gym 2" && outcome(renamed.iter().rev()).0[0].1 == "Gym 2");
    let both = [created, envelope("2", 5, "A", 2, added("p", "ea", 1)), envelope("3", 5, "B", 1, added("p", "eb", 2))];
    assert_eq!(outcome(&both).0[0].3, ["ea", "eb"]);
    assert_eq!(outcome(&both), outcome(both.iter().rev()));
}

#[test]
fn an_older_database_is_brought_up_to_date_and_a_newer_one_left_alone() {
    let folder = std::env::temp_dir().join(format!("blossom-library-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (old, new) = (folder.join("old.db"), folder.join("new.db"));
    let mut library = Library::open(&old, "A").unwrap();
    library.like(track(1)).unwrap();
    library.db.execute_batch("DROP TABLE track_length; DROP TABLE import_job; CREATE TABLE import_job (id TEXT NOT NULL PRIMARY KEY); PRAGMA user_version = 1").unwrap();
    // Copied while it is open, as the Kotlin app's would be.
    crate::copy(&old, &new).unwrap();
    let mut copy = Library::open(&new, "B").unwrap();
    assert_eq!(copy.liked().unwrap(), [track(1)]);
    copy.remember_length(&track(1).id, 5).unwrap();
    copy.db.execute_batch("SELECT error FROM import_job; PRAGMA user_version = 4").unwrap();
    drop((library, copy));
    assert!(Library::open(&new, "B").is_err());
    std::fs::remove_dir_all(folder).unwrap();
}

/// `testdata/kotlin.db` was written by the Kotlin app's own code (`DesktopRsFixtureTest`), with one of every operation.
#[test]
fn the_kotlin_apps_database_reads_the_same_and_its_operations_write_the_same() {
    let mut db = Connection::open_in_memory().unwrap();
    db.deserialize_read_exact("main", &include_bytes!("../testdata/kotlin.db")[..], include_bytes!("../testdata/kotlin.db").len(), false).unwrap();
    db.pragma_update(None, "journal_mode", "MEMORY").unwrap();
    let kotlin = Library::with(std::mem::replace(&mut db, Connection::open_in_memory().unwrap()), "kotlin-device", || 0).unwrap();

    let payloads = |library: &Library| -> Vec<String> {
        let mut query = library.db.prepare("SELECT payload FROM op_log ORDER BY device_id, seq").unwrap();
        query.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let operations = kotlin.operations_since("kotlin-device", 0).unwrap();
    let kinds: std::collections::HashSet<_> = operations.iter().map(|op| std::mem::discriminant(&op.op)).collect();
    assert_eq!(kinds.len(), 12, "one of every operation");
    let written: Vec<String> = operations.iter().map(|op| serde_json::to_string(&op.op).unwrap()).collect();
    assert_eq!(written, payloads(&kotlin));

    // The same operations give the same rows here as they did there, in every table made from them.
    let mut rust = Library::with(db, "rust-device", || 0).unwrap();
    assert_eq!(rust.receive(operations.clone()).unwrap(), operations.len());
    for table in ["op_log", "playlist", "playlist_entry", "liked_track", "play_event", "setting"] {
        let rows = |library: &Library| -> Vec<String> {
            let mut query = library.db.prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2")).unwrap();
            let columns = query.column_count();
            let row = |row: &rusqlite::Row| (0..columns).map(|i| row.get_ref(i).map(|v| format!("{v:?}"))).collect::<Result<Vec<_>, _>>().map(|v| v.join(" | "));
            query.query_map([], row).unwrap().map(Result::unwrap).collect()
        };
        assert!(!rows(&kotlin).is_empty());
        assert_eq!(rows(&rust), rows(&kotlin), "{table}");
    }

    let lists = kotlin.playlists().unwrap();
    assert_eq!((lists.len(), lists[0].name.as_str(), lists[0].count, lists[0].artwork.len()), (1, "Gym 2", 3, 1));
    let list = kotlin.playlist(&lists[0].id).unwrap().unwrap();
    let titles: Vec<_> = list.entries.iter().map(|e| e.track.as_ref().unwrap().title.as_str()).collect();
    assert_eq!(titles, ["Song 2", "Ünï \"code\" 🌸 / \\ \u{1}", "Song 3"]);
    assert_eq!((list.entries[1].confidence, list.entries[2].track.as_ref().unwrap().duration_ms), (Some(0.87), 201_000));
    assert_eq!(kotlin.setting("ui.theme").unwrap().as_deref(), Some("\"DARK\""));
}

#[test]
fn saved_lyrics_last_until_the_version_changes() {
    let folder = std::env::temp_dir().join(format!("blossom-lyrics-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("library.db");
    drop(Library::open(&path, "a").unwrap());
    let (one, two) = (track(1).id, track(2).id);
    let old = LyricsCache::open(&path, "rs-1").unwrap();
    old.put(&one, Some("{}"), 5).unwrap();
    old.put(&two, None, 6).unwrap();
    assert_eq!(old.get(&one).unwrap(), Some((Some("{}".into()), 5)));
    assert_eq!(old.get(&two).unwrap(), Some((None, 6)), "none found is an answer too");
    let new = LyricsCache::open(&path, "rs-2").unwrap();
    assert_eq!(new.get(&one).unwrap(), None);
    new.put(&two, Some("[]"), 7).unwrap();
    new.prune().unwrap();
    assert_eq!((old.get(&one).unwrap(), new.get(&two).unwrap()), (None, Some((Some("[]".into()), 7))));
    drop((old, new));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_second_connection_goes_on_where_the_first_is() {
    let folder = std::env::temp_dir().join(format!("blossom-opener-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut first = Library::with(Connection::open(folder.join("a.db")).unwrap(), "A", || 1_000).unwrap();
    assert!(!first.take_written());
    first.like(track(1)).unwrap();
    assert!(first.take_written() && !first.take_written());
    let mut second = first.opener().unwrap().open().unwrap();
    let from_the_future = envelope("x", 9_000, "B", 1, Operation::SettingChanged { key: "ui.theme".into(), json_value: "\"DARK\"".into() });
    let ones_own = envelope("y", 9_001, "B", 2, Operation::SettingChanged { key: "ui.glass".into(), json_value: "\"OFF\"".into() });
    second.receive(vec![from_the_future, ones_own]).unwrap();
    assert_eq!(first.setting("ui.theme").unwrap().as_deref(), Some("\"DARK\""));
    assert_eq!(first.setting("ui.glass").unwrap(), None, "belongs to one device");
    assert!(!first.take_written() && !second.take_written());
    first.unlike(&track(1).id).unwrap();
    let last = second.operations_since("A", 1).unwrap().remove(0);
    assert!(last.seq == 2 && last.hlc.wall_ms == 9_001, "later than all that came in on the other connection");
    second.trust("B", "Laptop", "00", 5).unwrap();
    second.saw("B", 7).unwrap();
    assert_eq!(first.paired().unwrap(), [crate::PeerDevice { id: "B".into(), name: "Laptop".into(), last_seen: Some(7) }]);
    first.forget("B").unwrap();
    assert!(second.paired().unwrap().is_empty() && device("M", 0).library.opener().is_none());
    // Windows doesn't delete files that are open.
    drop((first, second));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_song_is_found_by_its_cover() {
    let path = std::env::temp_dir().join(format!("blossom-cover-{}.db", std::process::id()));
    _ = std::fs::remove_file(&path);
    let mut library = Library::open(&path, "a").unwrap();
    let song = blossom_sources::Track { artwork_url: Some("https://x/sign/a's 100%.jpg?token=old".into()), ..track(3) };
    library.like(song.clone()).unwrap();
    assert_eq!(crate::song_with_cover(&path, "https://x/sign/a's 100%.jpg"), Some(song.id));
    assert_eq!(crate::song_with_cover(&path, "https://x/sign/b.jpg"), None);
    drop(library);
    std::fs::remove_file(path).unwrap();
}
