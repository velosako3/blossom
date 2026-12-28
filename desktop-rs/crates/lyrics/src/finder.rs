// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) at 21356206,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/{LyricsRepository,LyricsSource,LyricsHttp}.kt
// (GPL-3.0). Modified for blossom, 2026: in Rust, on threads; a deadline on waiting for priority; timed lyrics that run
// past the end of the track are rejected; name-matched ones are checked against Genius.
//! Which provider's lyrics to believe. Every source is asked at the same time and their answers are taken in order of
//! preference: a miss then costs what the slowest one needed, not the sum of them all.
//!
//! The recording is settled first: one small search names its ISRC, which the sources that file by recording are then
//! asked for, so they can't come back with the wrong edit.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use blossom_sources::ytm;
use reqwest::blocking::Client;

use crate::line::LyricLine;
use crate::providers::{self, bini, genius};
use crate::query::{Query, artist_for_search, known_as, title_for_search};
use crate::runs::split_background;
use crate::{Lyrics, Unreachable, lrc::regex};

const AGENT: &str = "blossom (https://github.com/velosako3/blossom)";
/// A lyric that arrives after the second chorus is of no use to anyone.
const TIMEOUT: Duration = Duration::from_secs(6);
/// How long the lookup waits to find out which recording this is.
const IDENTIFY: Duration = Duration::from_millis(2_500);
/// How long priority order is waited on. Past it, a source still pending no longer holds up an answer that is in.
const PRIORITY_WAIT: Duration = Duration::from_millis(2_500);
/// How long the check against Genius may add to a lookup.
const GENIUS_CHECK: Duration = Duration::from_secs(4);
/// Recordings kept in hand, so a track asked about twice is identified once.
const REMEMBERED: usize = 100;
/// Far more than any page of lyrics; anything longer isn't one.
const MAX_ANSWER: u64 = 8 * 1024 * 1024;

/// The databases, in the order their answers are taken. `LyricsSource.kt` has four more: two whose hosts have stopped
/// answering, and PaxSenix's two that need an API key the apps never set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    LrcRed,
    BiniLyrics,
    BetterLyrics,
    BetterLyricsPortato,
    PaxSenix,
    LyricsPlus,
    Unison,
    YoutubeTranscript,
    YoutubeMusic,
    KuGou,
    LrcLib,
    Musixmatch,
    Genius,
}

const ORDER: [Source; 13] = [
    Source::LrcRed,
    Source::BiniLyrics,
    Source::BetterLyrics,
    Source::BetterLyricsPortato,
    Source::PaxSenix,
    Source::LyricsPlus,
    Source::Unison,
    Source::YoutubeTranscript,
    Source::YoutubeMusic,
    Source::KuGou,
    Source::LrcLib,
    Source::Musixmatch,
    Source::Genius,
];

impl Source {
    fn label(self) -> &'static str {
        match self {
            Self::LrcRed => "lrc.red",
            Self::BiniLyrics => "BiniLyrics",
            Self::BetterLyrics => "BetterLyrics",
            Self::BetterLyricsPortato => "BetterLyrics Portato",
            Self::PaxSenix => "PaxSenix",
            Self::LyricsPlus => "LyricsPlus",
            Self::Unison => "Unison",
            Self::YoutubeTranscript => "YouTube captions",
            Self::YoutubeMusic => "YouTube Music",
            Self::KuGou => "KuGou",
            Self::LrcLib => "LRCLIB",
            Self::Musixmatch => "Musixmatch",
            Self::Genius => "Genius",
        }
    }
}

/// What the sources are asked: the song as a database would have indexed it.
#[derive(Clone, Debug)]
pub(crate) struct Song {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub video: String,
    /// The recording's ISRC, once known.
    pub isrc: Option<String>,
}

impl Song {
    /// The length in whole seconds, as query parameters carry it; `None` when unknown.
    pub fn seconds(&self) -> Option<String> {
        (self.duration_ms >= 1_000).then(|| (self.duration_ms / 1_000).to_string())
    }
}

/// What is worth keeping between lookups.
#[derive(Default)]
pub(crate) struct Memory {
    recordings: Mutex<VecDeque<(String, String)>>,
    /// The LyricsPlus mirror that answered last.
    pub mirror: Mutex<Option<&'static str>>,
    pub apple_token: Mutex<Option<String>>,
    pub musixmatch: Mutex<providers::musixmatch::Credentials>,
}

impl Memory {
    fn recording(&self, video: &str) -> Option<String> {
        self.recordings.lock().unwrap().iter().find(|(v, _)| v == video).map(|(_, isrc)| isrc.clone())
    }

    fn remember(&self, video: &str, isrc: Option<&str>) {
        let Some(isrc) = isrc.filter(|i| !i.trim().is_empty() && !video.is_empty()) else { return };
        let mut recordings = self.recordings.lock().unwrap();
        recordings.retain(|(v, _)| v != video);
        recordings.push_back((video.to_owned(), isrc.to_owned()));
        if recordings.len() > REMEMBERED {
            recordings.pop_front();
        }
    }
}

type Documents = HashMap<String, Arc<OnceLock<Option<String>>>>;

/// One lookup: the way to the network, shared by every source asked in it.
#[derive(Clone)]
pub(crate) struct Lookup {
    http: Client,
    pub youtube: Arc<ytm::Client>,
    pub memory: Arc<Memory>,
    /// Documents by URL, so that two sources after the same file make one request between them.
    documents: Arc<Mutex<Documents>>,
    /// Whether anything answered at all.
    reached: Arc<AtomicBool>,
    /// The lookup is settled: nothing more is asked for.
    over: Arc<AtomicBool>,
}

impl Lookup {
    /// Body of a successful request, `None` for any failure at all.
    pub fn get(&self, url: &str) -> Option<String> {
        self.request(url, &[("Accept", "application/json")], TIMEOUT)
    }

    pub fn request(&self, url: &str, headers: &[(&str, &str)], timeout: Duration) -> Option<String> {
        if self.over.load(Ordering::Relaxed) {
            return None;
        }
        let mut request = self.http.get(url).timeout(timeout);
        if !headers.iter().any(|(name, _)| *name == "User-Agent") {
            request = request.header("User-Agent", AGENT);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let answer = request.send().ok()?;
        self.reached.store(true, Ordering::Relaxed);
        let mut body = Vec::new();
        answer.error_for_status().ok()?.take(MAX_ANSWER).read_to_end(&mut body).ok()?;
        Some(String::from_utf8_lossy(&body).into_owned())
    }

    pub fn document(&self, url: &str) -> Option<String> {
        let slot = self.documents.lock().unwrap().entry(url.to_owned()).or_default().clone();
        slot.get_or_init(|| self.get(url)).clone()
    }

    /// Runs on a thread of its own: every source spends its time waiting for the network.
    pub fn spawn(&self, work: impl FnOnce(&Self) + Send + 'static) {
        let lookup = self.clone();
        // If there are no more threads to be had, the answer is that there is none.
        let _ = std::thread::Builder::new().name("lyrics".into()).stack_size(512 * 1024).spawn(move || work(&lookup));
    }
}

/// `url` with its query parameters; those without a value are left out.
pub(crate) fn url(base: &str, parameters: &[(&str, Option<&str>)]) -> String {
    let given = parameters.iter().filter_map(|(name, value)| value.filter(|v| !v.trim().is_empty()).map(|v| (*name, v)));
    reqwest::Url::parse_with_params(base, given).expect("a fixed address").into()
}

/// Finds lyrics online. Every call waits for the network: never call it from the thread that draws.
pub struct Finder {
    http: Client,
    youtube: Arc<ytm::Client>,
    memory: Arc<Memory>,
}

impl Finder {
    pub fn new(http: Client, youtube: Arc<ytm::Client>) -> Self {
        Self { http, youtube, memory: Arc::default() }
    }

    fn lookup(&self) -> Lookup {
        Lookup { http: self.http.clone(), youtube: self.youtube.clone(), memory: self.memory.clone(), documents: Arc::default(), reached: Arc::default(), over: Arc::default() }
    }

    pub fn find(&self, query: &Query) -> Result<Option<Lyrics>, Unreachable> {
        let lookup = self.lookup();
        let found = find(&lookup, query);
        lookup.over.store(true, Ordering::Relaxed);
        match found {
            Some(found) => Ok(Lyrics::of(found.lines, found.source.label())),
            None if lookup.reached.load(Ordering::Relaxed) => Ok(None),
            None => Err(Unreachable),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    source: Source,
    lines: Vec<LyricLine>,
}

impl Found {
    fn is_timed(&self) -> bool {
        self.lines.iter().any(|l| l.time > 0 || l.is_word_synced())
    }
}

fn find(lookup: &Lookup, query: &Query) -> Option<Found> {
    let mut artists: Vec<&str> = Vec::new();
    for artist in query.artists.iter().map(|a| known_as(a)) {
        if !artists.contains(&artist) {
            artists.push(artist);
        }
    }
    let video = query.video.clone().unwrap_or_default();
    let mut song = Song {
        title: title_for_search(&query.title),
        artist: artist_for_search(&artists.join(", ")).to_owned(),
        album: query.album.clone(),
        duration_ms: query.duration_ms,
        isrc: lookup.memory.recording(&video),
        video,
    };
    let mut hit = None;
    if song.isrc.is_none() {
        hit = bini::identify(lookup, &song, IDENTIFY);
        song.isrc = hit.as_ref().and_then(|h| h.isrc.clone()).filter(|i| !i.trim().is_empty());
        lookup.memory.remember(&song.video, song.isrc.as_deref());
    }
    let song = Arc::new(song);
    let hit = Arc::new(hit);
    let racer = |source: Source| {
        let (lookup, song, hit) = (lookup.clone(), song.clone(), hit.clone());
        Racer::new(source, move |answer| {
            lookup.spawn(move |lookup| {
                let _ = answer.send(fetch(lookup, source, &song, hit.as_ref().as_ref()));
            });
        })
    };
    let mut racers: Vec<Racer> = ORDER.into_iter().map(racer).collect();
    for racer in &mut racers {
        // Genius has no timing and is only asked if nothing better exists, or to check a song that was matched by its
        // name alone.
        if racer.source != Source::Genius || song.isrc.is_none() {
            racer.start();
        }
    }
    let picked = pick(&mut racers, PRIORITY_WAIT)?;
    if song.isrc.is_some() || picked.source == Source::Genius {
        return Some(picked);
    }
    // Name matches are where another song's lyrics come from. Genius, which must match title and artist, has the words
    // for most songs: timed lyrics that don't share them are another song's.
    let mut check = |source: Source| {
        let racer = racers.iter_mut().find(|r| r.source == source).expect("every source is in the race");
        racer.wait(Some(Instant::now() + GENIUS_CHECK)).cloned().flatten()
    };
    if let Some(reference) = check(Source::Genius) {
        return Some(if same_words(&picked.lines, &reference.lines) { picked } else { reference });
    }
    // Nothing to check against: timed lyrics that never sing the title are taken for another song's. LRCLIB answers
    // only for the same title by the same artist, so it is no name guess, and may still have the song itself.
    if picked.source != Source::LrcLib && picked.is_timed() && !mentions_title(&picked.lines, &song.title) {
        return check(Source::LrcLib).filter(Found::is_timed);
    }
    Some(picked)
}

fn fetch(lookup: &Lookup, source: Source, song: &Song, hit: Option<&bini::Hit>) -> Option<Found> {
    let lines = match source {
        Source::LrcRed => providers::lrc_red::lyrics(lookup, song),
        Source::BiniLyrics => {
            let (isrc, lines) = bini::lyrics(lookup, song, hit)?;
            lookup.memory.remember(&song.video, isrc.as_deref());
            Some(lines)
        }
        Source::BetterLyrics => providers::better_lyrics(lookup, song, false),
        Source::BetterLyricsPortato => providers::better_lyrics(lookup, song, true),
        Source::PaxSenix => providers::paxsenix::lyrics(lookup, song),
        Source::LyricsPlus => providers::lyrics_plus::lyrics(lookup, song),
        Source::Unison => providers::unison(lookup, song),
        Source::YoutubeTranscript => providers::youtube::transcript(lookup, &song.video),
        Source::YoutubeMusic => providers::youtube::lyrics_tab(lookup, &song.video),
        Source::KuGou => providers::kugou::lyrics(lookup, song),
        Source::LrcLib => providers::lrclib::lyrics(lookup, song),
        Source::Musixmatch => providers::musixmatch::lyrics(lookup, song),
        Source::Genius => genius::lyrics(lookup, song),
    }?;
    let fits = !providers::kugou::is_instrumental_notice(&lines) && !outlasts_track(&lines, song.duration_ms);
    fits.then(|| Found { source, lines: lines.into_iter().map(split_background).collect() })
}

type Answer = Option<Found>;

/// One source in the race: not asked yet, on its way, or answered.
struct Racer {
    source: Source,
    start: Option<Box<dyn FnOnce(mpsc::Sender<Answer>)>>,
    coming: Option<Receiver<Answer>>,
    answer: Option<Answer>,
}

impl Racer {
    fn new(source: Source, start: impl FnOnce(mpsc::Sender<Answer>) + 'static) -> Self {
        Self { source, start: Some(Box::new(start)), coming: None, answer: None }
    }

    fn start(&mut self) {
        if let Some(start) = self.start.take() {
            let (send, receive) = mpsc::channel();
            start(send);
            self.coming = Some(receive);
        }
    }

    /// Its answer, asking it first if need be; `None` if it hasn't come by `until`.
    fn wait(&mut self, until: Option<Instant>) -> Option<&Answer> {
        self.start();
        if let Some(coming) = &self.coming {
            let answer = match until {
                Some(until) => match coming.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Err(RecvTimeoutError::Timeout) => return None,
                    answer => answer.ok(),
                },
                None => coming.recv().ok(),
            };
            self.answer = Some(answer.flatten());
            self.coming = None;
        }
        self.answer.as_ref()
    }
}

/// The first timed answer in the racers' order; failing that, the first plain one.
fn pick(racers: &mut [Racer], priority_wait: Duration) -> Option<Found> {
    let deadline = Instant::now() + priority_wait;
    let mut plain: Option<Found> = None;
    let mut pending = Vec::new();
    // In order, for as long as the deadline allows; past it, whatever has already answered.
    for (i, racer) in racers.iter_mut().enumerate() {
        if racer.source == Source::Genius && (plain.is_some() || !pending.is_empty() || Instant::now() >= deadline) {
            pending.push(i);
            continue;
        }
        match racer.wait(Some(deadline)) {
            None => pending.push(i),
            Some(Some(found)) if found.is_timed() => return Some(found.clone()),
            Some(found) => plain = plain.or_else(|| found.clone()),
        }
    }
    // Nothing timed yet: wait for the rest.
    for i in pending {
        if racers[i].source == Source::Genius && plain.is_some() {
            continue;
        }
        match racers[i].wait(None) {
            Some(Some(found)) if found.is_timed() => return Some(found.clone()),
            Some(found) => plain = plain.or_else(|| found.clone()),
            None => {}
        }
    }
    plain
}

/// Words of three letters and more, in lower case.
fn words(text: &str) -> impl Iterator<Item = String> {
    let text = text.to_lowercase();
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3).map(str::to_owned).collect::<Vec<_>>().into_iter()
}

/// Whether two sets of lyrics are the same song's, maybe transcribed differently.
fn same_words(lines: &[LyricLine], reference: &[LyricLine]) -> bool {
    let all = |lines: &[LyricLine]| lines.iter().flat_map(|l| words(&l.text)).collect::<HashSet<_>>();
    let (a, b) = (all(lines), all(reference));
    a.is_empty() || b.is_empty() || a.intersection(&b).count() as f64 / a.len().min(b.len()) as f64 >= 0.35
}

/// Whether every word of the title is sung somewhere.
fn mentions_title(lines: &[LyricLine], title: &str) -> bool {
    regex!(BRACKETS, r"[(\[].*?[)\]]");
    let sung: HashSet<String> = lines.iter().flat_map(|l| words(&l.text)).collect();
    words(&BRACKETS.replace_all(title, " ")).all(|w| sung.contains(&w))
}

/// Timed lyrics that run more than 15 s past the end of the track are another song's.
fn outlasts_track(lines: &[LyricLine], duration_ms: i64) -> bool {
    duration_ms > 0 && lines.iter().any(|l| l.time > duration_ms + 15_000)
}

/// `LyricsPickTest.kt`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::LyricWord;

    const WAIT: Duration = Duration::from_millis(60);

    fn plain(source: Source) -> Answer {
        Some(Found { source, lines: vec![LyricLine::new(0, "plain")] })
    }

    fn timed(source: Source) -> Answer {
        Some(Found { source, lines: vec![LyricLine { words: vec![LyricWord::new(1_000, 1_500, "word")], ..LyricLine::new(1_000, "word") }] })
    }

    /// Answers after this many milliseconds, or never.
    fn racer(source: Source, after: Option<u64>, answer: Answer) -> Racer {
        Racer::new(source, move |send| {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(after.unwrap_or(60_000)));
                let _ = send.send(answer);
            });
        })
    }

    fn picked(mut racers: Vec<Racer>) -> Option<Source> {
        racers.iter_mut().filter(|r| r.source != Source::Genius).for_each(Racer::start);
        pick(&mut racers, WAIT).map(|f| f.source)
    }

    #[test]
    fn priority_beats_speed_within_the_deadline() {
        let race = vec![racer(Source::LrcRed, Some(20), timed(Source::LrcRed)), racer(Source::LrcLib, Some(0), timed(Source::LrcLib))];
        assert_eq!(picked(race), Some(Source::LrcRed));
    }

    #[test]
    fn a_stuck_source_holds_up_nothing_that_is_in() {
        let start = Instant::now();
        assert_eq!(picked(vec![racer(Source::LrcRed, None, None), racer(Source::LrcLib, Some(0), timed(Source::LrcLib))]), Some(Source::LrcLib));
        assert!(start.elapsed() < WAIT * 20);
        assert_eq!(picked(vec![racer(Source::LrcLib, Some(0), timed(Source::LrcLib)), racer(Source::KuGou, None, None)]), Some(Source::LrcLib));
    }

    #[test]
    fn slow_sources_still_answer_after_the_deadline() {
        let race = vec![racer(Source::LrcRed, Some(90), None), racer(Source::LrcLib, Some(120), timed(Source::LrcLib)), racer(Source::Genius, Some(0), plain(Source::Genius))];
        assert_eq!(picked(race), Some(Source::LrcLib));
        assert_eq!(picked(vec![racer(Source::LrcRed, Some(90), None), racer(Source::Genius, Some(0), plain(Source::Genius))]), Some(Source::Genius));
    }

    #[test]
    fn genius_is_not_asked_once_something_is_found() {
        let never = Racer::new(Source::Genius, |_| panic!("asked Genius"));
        assert_eq!(picked(vec![racer(Source::LrcRed, Some(0), None), racer(Source::YoutubeMusic, Some(0), plain(Source::YoutubeMusic)), never]), Some(Source::YoutubeMusic));
        assert_eq!(picked(vec![racer(Source::LrcRed, Some(0), None), racer(Source::Genius, Some(0), plain(Source::Genius))]), Some(Source::Genius));
    }

    /// Asks every provider for a song all of them have, and says what each answered.
    #[test]
    #[ignore = "asks the lyrics sites"]
    fn live() {
        let http = blossom_sources::http_client().unwrap();
        let finder = Finder::new(http.clone(), Arc::new(ytm::Client::new(http, Box::new(|| None))));
        let query = Query { title: "Bohemian Rhapsody".into(), artists: vec!["Queen".into()], album: None, duration_ms: 355_000, video: Some("fJ9rUzIMcZQ".into()) };
        let lookup = finder.lookup();
        let mut song = Song { title: query.title.clone(), artist: "Queen".into(), album: None, duration_ms: 355_000, video: "fJ9rUzIMcZQ".into(), isrc: None };
        let hit = bini::identify(&lookup, &song, TIMEOUT);
        song.isrc = hit.as_ref().and_then(|h| h.isrc.clone());
        println!("recording: {:?}", song.isrc);
        for source in ORDER {
            let start = Instant::now();
            let found = fetch(&lookup, source, &song, hit.as_ref()).map(|f| Lyrics::of(f.lines, source.label()).unwrap());
            println!("{:>21}: {:>5} ms, {:?}", source.label(), start.elapsed().as_millis(), found.map(|l| (l.timing, l.lines.len())));
        }
        let start = Instant::now();
        let found = finder.find(&query).expect("reachable").expect("lyrics");
        println!("the lookup: {} ms, {} from {}", start.elapsed().as_millis(), found.lines.len(), found.provider);
        assert!(found.text().contains("Is this the real life"));
    }

    fn lines(text: &[&str]) -> Vec<LyricLine> {
        text.iter().map(|t| LyricLine::new(1_000, *t)).collect()
    }

    #[test]
    fn lyrics_longer_than_the_song_are_another_songs() {
        let lines = [LyricLine::new(1_000, "a"), LyricLine::new(250_000, "b")];
        assert_eq!([180_000, 255_000, 0].map(|d| outlasts_track(&lines, d)), [true, false, false]);
    }

    #[test]
    fn another_songs_lyrics_dont_share_the_words() {
        let genius = lines(&["Nitrous really fucking with my brain", "Tryna see my kids, but they don't think I'm sane"]);
        assert!(!same_words(&lines(&["Oh, understand, girl, I'm out of sight", "B-B-B-B-Bound to fall in love"]), &genius));
        assert!(same_words(&lines(&["Nitrous really fuckin' with my brain", "Tryna see my kids but they don't think I'm sane"]), &genius));
    }

    #[test]
    fn the_title_is_sung_somewhere() {
        assert!(mentions_title(&lines(&["Nitrous really fucking with my brain"]), "NITROUS"));
        assert!(mentions_title(&lines(&["We ain't goin' to sleep 'til we see Diddy free"]), "FREE DIDDY"));
        assert!(!mentions_title(&lines(&["Oh, understand, girl, I'm out of sight"]), "NITROUS"));
        assert!(mentions_title(&lines(&["anything"]), "Go"), "too short to say anything");
    }
}
