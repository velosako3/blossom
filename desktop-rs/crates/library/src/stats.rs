// SPDX-License-Identifier: AGPL-3.0-or-later
//! `Period` and `StatsCalculator`: what was listened to in a week, a month or a year.

use std::collections::{HashMap, HashSet};

use blossom_sources::{AlbumRef, ArtistRef, Track};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use crate::op::PlayEvent;

const TOP: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PeriodKind {
    Week,
    Month,
    Year,
}

/// A calendar period in the listener's time zone. Weeks start on Monday. It starts and ends at local midnights, so a
/// week can be 167 or 169 hours long.
#[derive(Clone, Debug, PartialEq)]
pub struct Period {
    pub kind: PeriodKind,
    first: Date,
    zone: TimeZone,
}

impl Period {
    /// The one that holds a time in Unix milliseconds.
    pub fn containing(kind: PeriodKind, at: i64, zone: TimeZone) -> Self {
        let day = local(at, &zone).date();
        let first = match kind {
            PeriodKind::Week => day.saturating_sub(i64::from(day.weekday().to_monday_zero_offset()).days()),
            PeriodKind::Month => day.first_of_month(),
            PeriodKind::Year => day.first_of_year(),
        };
        Self { kind, first, zone }
    }

    fn moved(&self, by: i64) -> Self {
        let span = match self.kind {
            PeriodKind::Week => by.weeks(),
            PeriodKind::Month => by.months(),
            PeriodKind::Year => by.years(),
        };
        Self { first: self.first.saturating_add(span), ..self.clone() }
    }

    pub fn previous(&self) -> Self {
        self.moved(-1)
    }

    pub fn next(&self) -> Self {
        self.moved(1)
    }

    /// In Unix milliseconds.
    pub fn start(&self) -> i64 {
        // Midnight, or the first moment after it where the clock skips it.
        self.first.to_zoned_datetime(self.zone.clone()).map_or(i64::MAX, |start| start.timestamp().as_millisecond())
    }

    /// The first moment that is no longer in it.
    pub fn end(&self) -> i64 {
        self.next().start()
    }

    /// Whether a time is on its first day.
    pub(crate) fn starts_on_the_day_of(&self, at: i64) -> bool {
        self.first == local(at, &self.zone).date()
    }

    /// "November" or "2026"; a week has no name.
    pub fn name(&self) -> Option<String> {
        match self.kind {
            PeriodKind::Week => None,
            PeriodKind::Month => Some(self.first.strftime("%B").to_string()),
            PeriodKind::Year => Some(self.first.year().to_string()),
        }
    }

    /// "16–22 Nov 2026", "November 2026" or "2026".
    pub fn label(&self) -> String {
        let first = self.first;
        let month = |day: Date| day.strftime("%b").to_string();
        match self.kind {
            PeriodKind::Year => first.year().to_string(),
            PeriodKind::Month => first.strftime("%B %Y").to_string(),
            PeriodKind::Week => {
                let last = first.saturating_add(6.days());
                let end = format!("{} {} {}", last.day(), month(last), last.year());
                if first.year() != last.year() {
                    format!("{} {} {} – {end}", first.day(), month(first), first.year())
                } else if first.month() != last.month() {
                    format!("{} {} – {end}", first.day(), month(first))
                } else {
                    format!("{}–{end}", first.day())
                }
            }
        }
    }
}

fn local(at: i64, zone: &TimeZone) -> jiff::civil::DateTime {
    zone.to_datetime(Timestamp::from_millisecond(at).unwrap_or(Timestamp::UNIX_EPOCH))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ranked<T> {
    pub item: T,
    pub plays: usize,
    pub ms: i64,
}

/// One period's listening. Hours and weekdays are local, and the week starts on Monday.
#[derive(Clone, Debug)]
pub struct PeriodStats {
    pub total_ms: i64,
    pub counted: usize,
    pub tracks: Vec<Ranked<Track>>,
    pub artists: Vec<Ranked<ArtistRef>>,
    pub albums: Vec<Ranked<AlbumRef>>,
    pub by_hour: [i64; 24],
    pub by_weekday: [i64; 7],
    pub new_artists: Vec<ArtistRef>,
    pub streak: usize,
    /// None when nothing was listened to in the period before.
    pub change_percent: Option<f64>,
}

/// Artists and albums without an ID go by their name, whatever its case and spaces.
fn key(id: Option<&String>, name: &str) -> String {
    let Some(id) = id else {
        let name = name.trim().to_lowercase();
        let space = |c: char| matches!(c, ' ' | '\t'..='\r');
        return format!("name:{}", name.split(space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" "));
    };
    format!("id:{id}")
}

pub fn artist_key(artist: &ArtistRef) -> String {
    key(artist.id.as_ref(), &artist.name)
}

pub(crate) fn album_key(album: &AlbumRef) -> String {
    key(album.id.as_ref(), &album.title)
}

/// Stats from the plays that started in a period. The time counts every play; the rankings only those that count, then
/// the time, then the latest play. `firsts` has when an artist was first heard, by [`artist_key`].
pub fn compute(period: &Period, plays: &[PlayEvent], firsts: &HashMap<String, i64>, previous_ms: i64) -> PeriodStats {
    let within = period.start()..period.end();
    let plays: Vec<&PlayEvent> = plays.iter().filter(|play| within.contains(&play.started_at)).collect();
    let counted = || plays.iter().filter(|play| play.counted);
    let total_ms = plays.iter().map(|play| play.played_ms).sum();
    let (mut by_hour, mut by_weekday) = ([0; 24], [0; 7]);
    for play in &plays {
        let at = local(play.started_at, &period.zone);
        by_hour[at.hour() as usize] += play.played_ms;
        by_weekday[at.weekday().to_monday_zero_offset() as usize] += play.played_ms;
    }
    // New is who was never heard before; skipping a stranger doesn't count as hearing them.
    let mut seen = HashSet::new();
    let artists = counted().flat_map(|play| &play.track.artists).filter(|artist| seen.insert(artist_key(artist)));
    let new_artists = artists.filter(|artist| firsts.get(&artist_key(artist)).is_none_or(|at| within.contains(at))).cloned().collect();
    let mut days: Vec<Date> = counted().map(|play| local(play.started_at, &period.zone).date()).collect();
    days.sort_unstable();
    days.dedup();
    let (mut streak, mut run, mut before) = (0, 0, None);
    for day in days {
        run = if before == Some(day) { run + 1 } else { 1 };
        streak = streak.max(run);
        before = Some(day.saturating_add(1.day()));
    }
    PeriodStats {
        total_ms,
        counted: counted().count(),
        tracks: rank(&plays, |play| vec![(play.track.id.as_str().to_owned(), &play.track)]),
        artists: rank(&plays, |play| play.track.artists.iter().map(|artist| (artist_key(artist), artist)).collect()),
        albums: rank(&plays, |play| play.track.album.iter().map(|album| (album_key(album), album)).collect()),
        by_hour,
        by_weekday,
        new_artists,
        streak,
        change_percent: (previous_ms != 0).then(|| (total_ms - previous_ms) as f64 * 100.0 / previous_ms as f64),
    }
}

fn rank<'a, T: Clone + 'a>(plays: &[&'a PlayEvent], items: impl Fn(&'a PlayEvent) -> Vec<(String, &'a T)>) -> Vec<Ranked<T>> {
    struct Sum<'a, T> {
        item: &'a T,
        plays: usize,
        ms: i64,
        last: i64,
    }
    let mut sums: Vec<Sum<T>> = Vec::new();
    let mut places = HashMap::new();
    for play in plays {
        let mut seen = HashSet::new();
        for (key, item) in items(play) {
            if !seen.insert(key.clone()) {
                continue;
            }
            let place = *places.entry(key).or_insert_with(|| {
                sums.push(Sum { item, plays: 0, ms: 0, last: i64::MIN });
                sums.len() - 1
            });
            let sum = &mut sums[place];
            sum.plays += usize::from(play.counted);
            sum.ms += play.played_ms;
            sum.last = sum.last.max(play.started_at);
        }
    }
    sums.retain(|sum| sum.plays > 0);
    sums.sort_by_key(|sum| std::cmp::Reverse((sum.plays, sum.ms, sum.last)));
    sums.into_iter().take(TOP).map(|sum| Ranked { item: sum.item.clone(), plays: sum.plays, ms: sum.ms }).collect()
}

/// `StatsCalculatorTest`, `PeriodTest` and `PeriodLabelTest` of the Kotlin app.
#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn london() -> TimeZone {
        TimeZone::get("Europe/London").unwrap()
    }

    fn time(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
        date(year, month, day).at(hour, minute, 0, 0).to_zoned_datetime(london()).unwrap().timestamp().as_millisecond()
    }

    fn at(month: i8, day: i8, hour: i8, minute: i8) -> i64 {
        time(2026, month, day, hour, minute)
    }

    fn november() -> Period {
        Period::containing(PeriodKind::Month, at(11, 5, 12, 0), london())
    }

    fn artist(name: &str) -> ArtistRef {
        ArtistRef { id: None, name: name.into() }
    }

    fn track(id: &str, artists: &[&str], album: Option<&str>) -> Track {
        let mut track = crate::testing::track(0);
        track.id = blossom_sources::TrackId::new(blossom_sources::SourceKind::YoutubeMusic, id);
        track.artists = artists.iter().map(|name| artist(name)).collect();
        track.album = album.map(|title| AlbumRef { id: None, title: title.into() });
        track
    }

    fn play(track: &Track, started_at: i64, played_ms: i64) -> PlayEvent {
        PlayEvent { id: String::new(), track: track.clone(), started_at, played_ms, counted: true, device_id: "dev".into() }
    }

    fn none() -> HashMap<String, i64> {
        HashMap::new()
    }

    #[test]
    fn weeks_start_on_monday_at_midnight_and_can_be_an_hour_short() {
        let week = |at| Period::containing(PeriodKind::Week, at, london());
        assert_eq!(week(at(11, 22, 23, 59)).first, date(2026, 11, 16));
        assert_eq!(week(at(11, 23, 0, 0)).first, date(2026, 11, 23));
        let short = week(at(3, 29, 12, 0));
        assert_eq!(short.end() - short.start(), 167 * 3_600_000);
        assert_eq!(short.label(), "23–29 Mar 2026");
        // Week 53 of 2026.
        let last = week(at(12, 31, 12, 0));
        assert_eq!((last.label().as_str(), last.next().label().as_str()), ("28 Dec 2026 – 3 Jan 2027", "4–10 Jan 2027"));
        assert_eq!(last.next().previous(), last);
        assert_eq!(week(at(11, 30, 1, 0)).label(), "30 Nov – 6 Dec 2026");
    }

    #[test]
    fn months_and_years() {
        let january = Period::containing(PeriodKind::Month, at(1, 31, 23, 55), london());
        let labels = [&january, &january.next(), &january.previous(), &Period::containing(PeriodKind::Year, at(6, 1, 0, 0), london())].map(Period::label);
        assert_eq!(labels, ["January 2026", "February 2026", "December 2025", "2026"]);
    }

    #[test]
    fn a_play_over_the_end_of_the_month_counts_where_it_started() {
        let january = Period::containing(PeriodKind::Month, at(1, 5, 0, 0), london());
        let stats = compute(&january, &[play(&track("a", &["A"], None), at(1, 31, 23, 55), 600_000)], &none(), 0);
        assert_eq!((stats.total_ms, stats.counted), (600_000, 1));
    }

    #[test]
    fn ties_break_by_listening_time_and_lists_hold_five() {
        let (a, b) = (track("a", &["A"], None), track("b", &["B"], None));
        let plays: Vec<_> = (3..6).flat_map(|hour| [play(&a, at(11, 3, hour, 0), 60_000), play(&b, at(11, 3, hour, 0), 120_000)]).collect();
        let stats = compute(&november(), &plays, &none(), 0);
        assert_eq!(stats.tracks.iter().map(|t| (&t.item.id, t.plays)).collect::<Vec<_>>(), [(&b.id, 3), (&a.id, 3)]);
        let many: Vec<_> = (0..8)
            .flat_map(|i| {
                let track = track(&format!("t{i}"), &[&format!("Artist {i}")], Some(&format!("Album {i}")));
                (0..8 - i).map(move |n| play(&track, at(11, 1 + n, 12, 0), 60_000))
            })
            .collect();
        let stats = compute(&november(), &many, &none(), 0);
        assert_eq!((stats.tracks.len(), stats.artists.len(), stats.albums.len()), (5, 5, 5));
        assert_eq!(stats.tracks[0].item.id, many[0].track.id);
    }

    #[test]
    fn every_artist_counts_under_its_own_name() {
        let duet = track("d", &["Kanye West", "Ty Dolla Sign"], None);
        let stats = compute(&november(), &[play(&duet, at(11, 3, 1, 0), 60_000)], &none(), 0);
        assert_eq!(stats.artists.iter().map(|a| a.item.name.as_str()).collect::<Vec<_>>(), ["Kanye West", "Ty Dolla Sign"]);
        let (one, two) = (track("x", &["  The  Band "], None), track("y", &["the band"], None));
        let stats = compute(&november(), &[play(&one, at(11, 2, 23, 30), 60_000), play(&two, at(11, 2, 23, 40), 60_000)], &none(), 0);
        assert_eq!((stats.by_hour[23], stats.by_weekday[0]), (120_000, 120_000));
        assert_eq!((stats.artists.len(), stats.artists[0].plays), (1, 2));
    }

    #[test]
    fn artists_are_new_when_first_heard_in_the_period() {
        let (old, fresh, stranger) = (track("o", &["Old Band"], None), track("f", &["Fresh Face"], None), track("s", &["Stranger"], None));
        let firsts = HashMap::from([(artist_key(&old.artists[0]), at(10, 15, 12, 0)), (artist_key(&fresh.artists[0]), at(11, 2, 12, 0))]);
        let skipped = PlayEvent { counted: false, ..play(&stranger, at(11, 4, 12, 0), 10_000) };
        let stats = compute(&november(), &[play(&old, at(11, 2, 12, 0), 60_000), play(&fresh, at(11, 2, 12, 0), 60_000), skipped], &firsts, 0);
        assert_eq!(stats.new_artists, [artist("Fresh Face")]);
    }

    #[test]
    fn streaks_and_the_change() {
        let song = track("s", &["A"], None);
        let mut plays: Vec<_> = [1, 2, 3, 5, 6].map(|day| play(&song, at(11, day, 12, 0), 60_000)).into();
        plays.push(PlayEvent { counted: false, ..play(&song, at(11, 7, 12, 0), 60_000) });
        let stats = compute(&november(), &plays, &none(), 0);
        assert_eq!((stats.streak, stats.change_percent), (3, None));
        let stats = compute(&november(), &[play(&song, at(11, 1, 12, 0), 150 * 60_000)], &none(), 100 * 60_000);
        assert_eq!(stats.change_percent, Some(50.0));
    }
}
