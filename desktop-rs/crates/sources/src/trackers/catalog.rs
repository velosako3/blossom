// SPDX-License-Identifier: AGPL-3.0-or-later
//! `TrackerCatalog.kt`: every unreleased song of an artist, from ArtistGrid's trackers (the main one, its alternates and a
//! tab of remixes), yetracker.cc for Ye, and collections on archive.org. The same song from several trackers is kept once,
//! with all its links. Catalogues are kept on disk; an old one is better than none when the network is down.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use regex_lite::Regex;
use reqwest::blocking::Client;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::hosts::normalize;
use super::parser::{self, Tab, is_ye};
use super::{ArtistCatalog, Era, TrackerArtist, TrackerSong, USER_AGENT};
use crate::Error;
use crate::json::{list, object, string, written};
use crate::text::{is_letter, is_number, parameter, path_part, words};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long a catalogue counts as new.
const FRESH_MS: i64 = DAY_MS / 2;
/// Some trackers are slow to answer.
const TIMEOUT: Duration = Duration::from_secs(120);
const ARCHIVE_ITEMS: usize = 40;
/// ArtistGrid's directory: `name,url,credit,links_work,updated,best`, where `url` is the tracker's ID.
const ARTISTS_CSV: &str = "https://artists.artistgrid.cx/artists.csv";

/// The ready-made catalogues: always shown, their trackers known even when the directory can't be read.
const CURATED: &[(&str, &[&str])] = &[
    ("Kanye West", &["12nGHPPh5dVTfLuBLVQYzC3QgPxKfvp-jgCoNccvEasM", "1BE6mXto2cNvtzsTd6XVx8hKgXN_i27H8jq_ivfW_pwg"]),
    ("Lil Uzi Vert", &["1zqqdIds1iwnx4lh29iF1IlraeuqfGhxH9qLNlWOnryo", "1MuPypaJqrTqVR3wtEEN0B4dvXHga9Z4Cb-GfXdY9IvU", "19jsHFFWjAvUGeGTWq6zFgtfJQBuHipmgZ0BoVhmo6pg"]),
    ("Chief Keef", &["1oDE9gTnEG7ufPQIOMjLTegfI47qtgNCxngmxxHZL4qA"]),
    ("Playboi Carti", &["1ivoRJskby8zykhH_szifY4a1HIQCTnVh6c2WfIfMbkM", "1Irtfvymu26CShYowLMMfD-rM0o9CJqE6-BBSlYsAaF4", "1f9EhsBIoZsrzzz-5KsVlDA-jo0yFDt8ccZHlCTyNDcE"]),
    ("Kendrick Lamar", &["1i4OQglDHiiqMDthqfUFPutGmpZzK7n63LaoWApqhQXI"]),
    ("Juice WRLD", &["1tD3ytt5wPx4zfcefXi5ATeYhIiDaugWjMS46nZrP568", "1TyFhO3zyaZ1EpMT224HslkAC7w5yrHQU3XA3k1iIYe8", "14iOJlHRgLj8CoiPv_n9uAms85ougSkSBUh7iNJVeNDs"]),
    ("Travis Scott", &["1gJqbQrb3dIWF-PLMsKkNUrftpQb8zxsZFDAIpSvT5Fo"]),
    ("Ken Carson", &["1OARID98xCqRaBr8gyQCvI3aD4jKQDGgtedyRaiP_pyo"]),
    ("Destroy Lonely", &["1J16EyxHqZD4m0VZ6g6SoY_1GC21TU7P2kk9FeteSKvE", "1JR_1VvRntK0CTb4hWN_p5ubWNR2xJpN_U7Tu5I9KE0w"]),
    ("Frank Ocean", &["franktracker.net"]),
    ("Tyler, The Creator", &["tylertracker.net"]),
    ("Drake", &["1v55XAPLzw1iuWxH1OQKajCIYPhW2BXcLoV4mXDZ55DI", "1VP0mGlfR_6nCDcq1S28JQgtbwKP9qzWFJY1R91meQso"]),
    ("Future", &["13tFcw7Zw5YNoPJuU8kdFXmfi8ffPI7jY0sExPWgBtKY", "1oTBrP-LZFNFUpkGMako-W7LeN6k0zGn5iOTWZiJnG-A", "1KAFxqfqinvf-zGnglM1FgfIUnd1lzC6SmgxEYT-RYDI", "1HGv5U1Tf4HhEvVW0WNmGm0Q6BkRi37Gkhowz-OHJe40"]),
    ("Young Thug", &["12zc2reK5y8XP6SQhv1ujQtiG9VpJy7yDWwDuE-S-wpc", "1RWeaWFGEeUfGrVqY4XX0CgMfjlPsM5KHqiKBb8wtXKQ"]),
    ("XXXTENTACION", &["1vMEIba05N8zD2iSh_knAkAMzyrm9rtreu1NJeyNZj0I"]),
    ("Lil Peep", &["1kF3KZUjtwiJxxP0GCXJ0VmX7bA2JdwnKa-j1GCaoeC8", "1hG4Qxb75FMQXiqTa-k393lv557zZ7zPT-lX4lUGT4NM", "1inLqHXfTLm5CPpEE2tUoTepm8CjUZ1UgB9iIEzurF5A", "1yZTHGMjtB3BDAK_Yz21Fk4nyHt8ZuUF1xVE9S1HwbRA"]),
    ("Yeat", &["1FUzAZyTCgFTVxQ--qbCAS2bUk4dsAw6ASxwjURPHbyI"]),
    ("Don Toliver", &["1qsO4SuzzB17d5orqbKWHsaQsRdk0lzTSF9rV2FwQf-Q", "1Xeoh2lXnO93BTFpwTH4IzZSfPHouC1wBdyUDx-Qamjs", "1yJsfK8jH1SyGCwM7iY1XRjrd4LgIqjAfIl50Qy_9o8Q"]),
    ("Trippie Redd", &["1hZdGFBZmukWGH4IlnH0NJvphwEct2XEMJT_moTFhTvc", "1FNvDiC75Fv3wvYBt1SQ9JpF2D5SR-LpPzJg2X7xGYQQ"]),
    ("Pop Smoke", &["1-Kd8molYeR1WpmWR81DqmSCGng3g-AVmZfgd752kh3M"]),
    ("The Weeknd", &["1luU-KL_vKt72goUpSO2F0qMvXyqaT_q8VwYNjPeLgTg"]),
    ("Lil Wayne", &["1CpQtbjAVFzwXF46IHxa6u_gzZGwcU0-M8cTRr8wNlvI"]),
    ("Kid Cudi", &["1fj9HcbyLbu5NGwJzbl1lExQud3FNKv-JUU6NY4OKM9Y", "18kP6UsFxxLujX95QweZCwb0K5-J6b2KJHJpAFUbm2iM"]),
    ("Gunna", &["1P_BA-CIy05lDl9j1H06awxNqvXYJcD-KeBPVdgTO7Eo"]),
    ("NAV", &["1xiw-nyfRhizLuSa07FCv73yrMX0HgyhCuipTmcjKkvQ", "1No_p3kfh_2ecmmlO-XwtgGtgYxCv7rdde5KuCY0mTkY"]),
    ("Rihanna", &["1HMqjw55sCPUGyI_UBc-JcO881FHzUTX08NvQY9oa61k", "1DKf6MBZ6KcKoKFH5Vnl1qc3CrPIiHey-EgOrpKpLZQo"]),
];

pub fn curated() -> Vec<TrackerArtist> {
    CURATED.iter().map(|(name, trackers)| TrackerArtist { name: (*name).into(), trackers: trackers.iter().map(|id| (*id).into()).collect() }).collect()
}

/// Every call but the constructor may wait for the network.
pub struct Catalogs {
    http: Client,
    folder: PathBuf,
    artists: Mutex<Option<(i64, Vec<TrackerArtist>)>>,
    now: fn() -> i64,
}

impl Catalogs {
    pub fn new(http: Client, folder: PathBuf) -> Self {
        Self { http, folder, artists: Mutex::default(), now: || std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as i64 }
    }

    /// All artists on ArtistGrid, alternates under one name, the ready-made ones first.
    pub fn artists(&self) -> Vec<TrackerArtist> {
        let now = (self.now)();
        let mut known = self.artists.lock().unwrap();
        if let Some((at, artists)) = &*known
            && now - at < DAY_MS
        {
            return artists.clone();
        }
        let fetched = self.text(ARTISTS_CSV).ok().map(|csv| group(rows(&csv))).filter(|artists| !artists.is_empty());
        if let Some(artists) = &fetched {
            self.write("artists.json", artists);
        }
        let artists = merge_artists(fetched.or_else(|| self.read("artists.json")).unwrap_or_default());
        *known = Some((now, artists.clone()));
        artists
    }

    /// `refresh` asks the trackers even if the catalogue is new.
    pub fn catalog(&self, artist: &TrackerArtist, refresh: bool) -> Result<ArtistCatalog, Error> {
        let file = format!("{}.json", cache_key(&artist.name));
        let known: Option<ArtistCatalog> = self.read(&file);
        let now = (self.now)();
        if !refresh && let Some(known) = known.as_ref().filter(|known| now - known.fetched_at_ms < FRESH_MS) {
            return Ok(known.clone());
        }
        match (self.fetch(artist, now), known) {
            (Ok(fresh), None) => {
                self.write(&file, &fresh);
                Ok(fresh)
            }
            (Ok(fresh), Some(_)) if !fresh.eras.is_empty() => {
                self.write(&file, &fresh);
                Ok(fresh)
            }
            (_, Some(known)) => Ok(known),
            (Err(e), None) => Err(e),
        }
    }

    fn fetch(&self, artist: &TrackerArtist, now: i64) -> Result<ArtistCatalog, Error> {
        let name = artist.name.as_str();
        let found: Vec<Vec<Era>> = std::thread::scope(|scope| {
            let trackers: Vec<_> = artist.trackers.iter().map(|id| scope.spawn(move || self.tracker(id, name))).collect();
            let ye = is_ye(name).then(|| scope.spawn(move || self.yetracker(name)));
            let archive = self.archive(name).unwrap_or_default();
            let answers = trackers.into_iter().chain(ye).map(|thread| thread.join().ok().and_then(Result::ok).unwrap_or_default());
            answers.chain([archive]).collect()
        });
        if found.iter().all(Vec::is_empty) {
            return Err(Error::Failed(format!("no tracker answered for {name}")));
        }
        Ok(ArtistCatalog { artist: name.into(), eras: merge(&found), fetched_at_ms: now })
    }

    fn tracker(&self, id: &str, artist: &str) -> Result<Vec<Era>, Error> {
        let tab = Tab { artist, source: "ArtistGrid", edits: false };
        let base = format!("https://trackerapi.artistgrid.cx/sh/{}/", path_part(id));
        let main = self.json(&base)?;
        let mut eras = parser::parse(&main, tab);
        // Fan edits and remixes are a group of their own.
        let name = |tab: &Value| tab.get("name").and_then(written).unwrap_or_default().to_lowercase();
        let slug = list(&main, "tabs").iter().find(|tab| name(tab).contains("remix")).and_then(|tab| written(tab.get("slug")?));
        if let Some(remixes) = slug.and_then(|slug| self.json(&format!("{base}?tab={}", parameter(&slug))).ok()) {
            let kind = if is_ye(artist) { "Yedits" } else { "Fan edits" };
            eras.extend(parser::parse(&remixes, Tab { edits: true, ..tab }).into_iter().map(|era| Era { name: format!("{} · {kind}", era.name), ..era }));
        }
        Ok(eras)
    }

    fn yetracker(&self, artist: &str) -> Result<Vec<Era>, Error> {
        Ok(parser::parse(&self.json("https://yetracker.cc/api/tab/main")?, Tab { artist, source: "yetracker.cc", edits: false }))
    }

    /// Items of archive.org credited to the artist that collect unreleased songs. Each becomes an era.
    fn archive(&self, artist: &str) -> Result<Vec<Era>, Error> {
        static SKIP: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b(?:ai|ai-g|podcast|episode|interview|instrumentals?|karaoke|live at|concert|reaction)\b").unwrap());
        let query = format!(
            "creator:(\"{artist}\") AND mediatype:audio AND (unreleased OR leak OR leaks OR leaked OR scrapped OR sessions OR demos OR snippets OR vault OR lost)"
        );
        let address = format!("https://archive.org/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title&rows={ARCHIVE_ITEMS}&output=json", parameter(&query));
        let answer = self.json(&address)?;
        let items = object(&answer, &["response"]).map_or(&[][..], |response| list(response, "docs"));
        let items: Vec<(&str, &str)> = items.iter().filter_map(|item| string(item, "identifier").map(|id| (id, string(item, "title").unwrap_or(id)))).filter(|(_, title)| !SKIP.is_match(title)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            let mut found = Vec::new();
            loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((id, title)) = items.get(at) else { return found };
                found.extend(self.archive_item(id, title, artist).ok().filter(|era| !era.songs.is_empty()).map(|era| (at, era)));
            }
        };
        let mut found: Vec<(usize, Era)> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap_or_default()).collect()
        });
        found.sort_by_key(|(at, _)| *at);
        Ok(found.into_iter().map(|(_, era)| era).collect())
    }

    fn archive_item(&self, id: &str, title: &str, artist: &str) -> Result<Era, Error> {
        let about = self.json(&format!("https://archive.org/metadata/{}", path_part(id)))?;
        Ok(archive_era(&about, id, title, artist))
    }

    fn text(&self, address: &str) -> Result<String, Error> {
        Ok(self.http.get(address).header("User-Agent", USER_AGENT).timeout(TIMEOUT).send()?.error_for_status()?.text()?)
    }

    fn json(&self, address: &str) -> Result<Value, Error> {
        serde_json::from_str(&self.text(address)?).map_err(|e| Error::Failed(e.to_string()))
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&std::fs::read(self.folder.join(name)).ok()?).ok()
    }

    /// Only a help for the next time: what can't be written is fetched again.
    fn write(&self, name: &str, value: &impl Serialize) {
        let part = self.folder.join(format!("{name}.tmp"));
        let write = || {
            std::fs::create_dir_all(&self.folder)?;
            std::fs::write(&part, serde_json::to_vec(value)?)?;
            std::fs::rename(&part, self.folder.join(name))
        };
        let _ = write();
    }
}

fn archive_era(about: &Value, id: &str, title: &str, artist: &str) -> Era {
    static AUDIO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)mp3|flac|wave|aiff|ogg|m4a|aac|apple lossless").unwrap());
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d+[\s.\-_]+").unwrap());
    let field = |file: &Value, key| file.get(key).and_then(written);
    let name = format!("Archive · {title}");
    // One copy of each song: what was uploaded, not what archive.org made of it.
    let is_song = |file: &&Value| field(file, "source").as_deref() == Some("original") && AUDIO.is_match(&field(file, "format").unwrap_or_default());
    let song = |file: &Value| {
        let path = field(file, "name")?;
        let of_name = || {
            let last = path.rsplit('/').next().unwrap_or(&path);
            NUMBER.replace(last.rsplit_once('.').map_or(last, |(name, _)| name), "").into_owned()
        };
        let length = field(file, "length").map_or(0.0, |text| text.parse::<f64>().unwrap_or_else(|_| parser::length(&text) as f64 / 1000.0));
        Some(TrackerSong {
            title: parser::clean_title(&field(file, "title").unwrap_or_else(of_name)),
            artist: artist.into(),
            era: name.clone(),
            duration_ms: (length * 1000.0) as i64,
            kind: "Full".into(),
            links: vec![format!("https://archive.org/download/{}/{}", path_part(id), path.split('/').map(path_part).collect::<Vec<_>>().join("/"))],
            source: "archive.org".into(),
            ..TrackerSong::default()
        })
    };
    let songs = list(about, "files").iter().filter(is_song).filter_map(song).collect();
    Era { artwork_url: Some(format!("https://archive.org/services/img/{}", path_part(id))), description: None, songs, name }
}

/// The ready-made ones first, with what the directory knows about them, then the others.
fn merge_artists(directory: Vec<TrackerArtist>) -> Vec<TrackerArtist> {
    let is = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let known = curated();
    let first = known.iter().map(|known| {
        let Some(listed) = directory.iter().find(|artist| is(&artist.name, &known.name)) else { return known.clone() };
        let mut trackers = known.trackers.clone();
        trackers.extend(listed.trackers.iter().filter(|id| !known.trackers.contains(id)).cloned());
        TrackerArtist { name: listed.name.clone(), trackers }
    });
    let first: Vec<TrackerArtist> = first.collect();
    first.into_iter().chain(directory.iter().filter(|artist| !known.iter().any(|known| is(&known.name, &artist.name))).cloned()).collect()
}

/// Alternates are listed as "Playboi Carti [Alt #2]" or "Kanye West (V3 Grailer)": each joins the artist it names. A mirror
/// of a site that is read directly is left out.
fn group(entries: Vec<(String, String)>) -> Vec<TrackerArtist> {
    static NOT_A_TRACKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[info]|fit pics|do not use|larp|\bart\b tracker|template").unwrap());
    static TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[\[(][^\])]*[\])]\s*$").unwrap());
    let entries: Vec<_> = entries.into_iter().filter(|(name, id)| !NOT_A_TRACKER.is_match(name) && id != "yetracker.net").collect();
    let names: HashSet<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    let base = |name: &str| {
        let mut name = name.trim().to_owned();
        loop {
            let shorter = TAIL.replace(&name, "").trim().to_owned();
            if shorter == name || shorter.is_empty() {
                return name;
            }
            if names.contains(shorter.as_str()) {
                return shorter;
            }
            name = shorter;
        }
    };
    let mut found: Vec<TrackerArtist> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for (name, id) in &entries {
        let name = base(name);
        let at = *places.entry(name.clone()).or_insert_with(|| {
            found.push(TrackerArtist { name, trackers: Vec::new() });
            found.len() - 1
        });
        if !found[at].trackers.contains(id) {
            found[at].trackers.push(id.clone());
        }
    }
    found
}

fn plain(text: &str) -> String {
    words(&text.to_lowercase(), |c| is_letter(c) || is_number(c) || c == '[' || c == ']')
}

/// Entries with a link in common, or with the same name in the same era, are one song: what the first source says about it
/// counts, the links are joined. Eras stay in the order they first appear in.
fn merge(sources: &[Vec<Era>]) -> Vec<Era> {
    let mut eras: Vec<Era> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    // Where the song with a link or a name is.
    let mut slots: HashMap<String, (usize, usize)> = HashMap::new();
    for era in sources.iter().flatten() {
        let key = plain(&era.name);
        let at = *places.entry(key.clone()).or_insert_with(|| {
            eras.push(Era { name: era.name.clone(), ..Era::default() });
            eras.len() - 1
        });
        eras[at].artwork_url = eras[at].artwork_url.take().or_else(|| era.artwork_url.clone());
        eras[at].description = eras[at].description.take().or_else(|| era.description.clone());
        for song in &era.songs {
            let mut keys: Vec<String> = song.links.iter().filter_map(|link| normalize(link)).collect();
            keys.push(format!("{key}|{}", plain(&song.title)));
            let slot = keys.iter().find_map(|key| slots.get(key)).copied();
            let slot = match slot {
                None => {
                    eras[at].songs.push(song.clone());
                    (at, eras[at].songs.len() - 1)
                }
                Some(slot) => {
                    let known = &mut eras[slot.0].songs[slot.1];
                    for link in &song.links {
                        if !known.links.contains(link) {
                            known.links.push(link.clone());
                        }
                    }
                    if known.duration_ms <= 0 {
                        known.duration_ms = song.duration_ms;
                    }
                    slot
                }
            };
            for key in keys {
                slots.entry(key).or_insert(slot);
            }
        }
    }
    eras.retain(|era| !era.songs.is_empty());
    eras
}

fn cache_key(name: &str) -> String {
    let words: Vec<String> = name.to_lowercase().split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit()).filter(|word| !word.is_empty()).map(str::to_owned).collect();
    format!("catalog-{}", words.join("-"))
}

/// Names and tracker IDs of the directory, without the trackers whose links are known to be dead.
fn rows(csv: &str) -> Vec<(String, String)> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut row, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = csv.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' | '\r' if !quoted => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    let mut rows = rows.into_iter();
    let header = rows.next().unwrap_or_default();
    let column = |name: &str| header.iter().position(|title| title.trim().trim_start_matches('\u{feff}') == name);
    let (Some(name), Some(url), works) = (column("name"), column("url"), column("links_work")) else { return Vec::new() };
    let cell = |row: &[String], at: usize| row.get(at).map(|text| text.trim().to_owned()).unwrap_or_default();
    let read = |row: Vec<String>| {
        let found = (cell(&row, name), cell(&row, url));
        (!found.0.is_empty() && !found.1.is_empty() && works.is_none_or(|at| cell(&row, at) != "0")).then_some(found)
    };
    rows.filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::parser::tests::sample;

    fn artist(name: &str, trackers: &[&str]) -> TrackerArtist {
        TrackerArtist { name: name.into(), trackers: trackers.iter().map(|id| (*id).to_owned()).collect() }
    }

    #[test]
    fn alternates_join_their_artist() {
        let entries = [
            ("Kanye West", "a"), ("Playboi Carti", "b"), ("Playboi Carti [Alt #2]", "c"), ("Kanye West (V3 Grailer)", "d"),
            ("Kanye West (yetracker.net)", "yetracker.net"), ("Juice WRLD [Info]", "e"), ("Juice WRLD", "f"), ("Slayr [Alt]", "g"),
        ];
        let grouped = group(entries.map(|(name, id)| (name.to_owned(), id.to_owned())).into());
        assert_eq!(grouped, [artist("Kanye West", &["a", "d"]), artist("Playboi Carti", &["b", "c"]), artist("Juice WRLD", &["f"]), artist("Slayr", &["g"])]);
        let all = merge_artists(grouped);
        assert_eq!((all[0].name.as_str(), all[0].trackers.len(), all.len()), ("Kanye West", 4, CURATED.len() + 1));
        assert_eq!(all.last().unwrap().name, "Slayr");
    }

    #[test]
    fn the_directory() {
        let csv = "\u{feff}name,url,credit,links_work\r\n\"Tyler, The \"\"Creator\"\"\",id1,x,1\r\nDead,id2,x,0\nLast,id3";
        assert_eq!(rows(csv), [("Tyler, The \"Creator\"".to_owned(), "id1".to_owned()), ("Last".into(), "id3".into())]);
        assert!(rows("a,b\n1,2").is_empty());
    }

    #[test]
    fn the_same_song_of_two_trackers_is_kept_once() {
        let song = |title: &str, era: &str, link: &str, source: &str| TrackerSong { title: title.into(), era: era.into(), kind: "Full".into(), links: vec![link.into()], source: source.into(), ..TrackerSong::default() };
        let other = vec![
            Era { name: "DONDA [V1]".into(), songs: vec![song("Nitrous [V2]", "DONDA [V1]", "https://imgur.gg/f/abc", "yetracker.cc"), song("New One", "DONDA [V1]", "https://pillows.su/f/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "yetracker.cc")], ..Era::default() },
            Era { name: "Archive · Leaks".into(), songs: vec![song("Wolves", "Archive · Leaks", "https://archive.org/download/x/wolves.mp3", "")], ..Era::default() },
        ];
        let merged = merge(&[sample("Kanye West"), other]);
        assert_eq!(merged.iter().map(|era| era.name.as_str()).collect::<Vec<_>>(), ["DONDA [V1]", "Archive · Leaks"]);
        assert_eq!(merged[0].songs.len(), 5);
        let nitrous = &merged[0].songs[0];
        assert_eq!((nitrous.links.len(), nitrous.source.as_str()), (2, "ArtistGrid"));
    }

    #[test]
    fn uploads_to_the_archive() {
        let about = serde_json::json!({ "files": [
            { "name": "cd 1/02. Söng.flac", "source": "original", "format": "Flac", "length": "61.5" },
            { "name": "cd 1/02. Söng.mp3", "source": "derivative", "format": "VBR MP3" },
            { "name": "a.mp3", "title": "✨ Named", "source": "original", "format": "MP3", "length": "2:03" },
            { "name": "cover.jpg", "source": "original", "format": "JPEG" },
        ] });
        let era = archive_era(&about, "an item", "Vault", "X");
        assert_eq!(era.name, "Archive · Vault");
        let songs: Vec<_> = era.songs.iter().map(|song| (song.title.as_str(), song.duration_ms, song.links[0].as_str())).collect();
        assert_eq!(songs, [("Söng", 61_500, "https://archive.org/download/an%20item/cd%201/02.%20S%C3%B6ng.flac"), ("Named", 123_000, "https://archive.org/download/an%20item/a.mp3")]);
    }
}
