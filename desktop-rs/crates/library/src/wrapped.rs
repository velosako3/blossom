// SPDX-License-Identifier: AGPL-3.0-or-later
//! `WrappedDeckBuilder`: the cards a period's listening is told with.

use blossom_sources::{AlbumRef, ArtistRef, Track};

use crate::stats::{Period, PeriodKind, PeriodStats, Ranked, album_key};

/// Fewer plays than this don't make a story.
const FEWEST_PLAYS: usize = 5;

/// One card, with just what it shows. `cover` is an address.
#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    Intro { period: Period, cover: Option<String> },
    TotalMinutes { minutes: i64, plays: usize },
    TopSong(Ranked<Track>),
    TopSongs(Vec<Ranked<Track>>),
    TopArtist { artist: Ranked<ArtistRef>, cover: Option<String> },
    TopArtists(Vec<Ranked<ArtistRef>>),
    TopAlbum { album: Ranked<AlbumRef>, cover: Option<String> },
    /// `peak` is the busiest hour.
    ListeningClock { by_hour: [i64; 24], peak: usize },
    NewArtists(Vec<ArtistRef>),
    Streak(usize),
    /// In percent, more or less than in the period before.
    Comparison(f64),
    Summary { period: Period, minutes: i64, song: Option<String>, artist: Option<String>, cover: Option<String> },
    NotEnoughData,
}

/// The story of a period in a fixed order, without the cards there is nothing for.
pub fn deck(period: &Period, stats: Option<&PeriodStats>) -> Vec<Card> {
    let Some(stats) = stats.filter(|stats| stats.counted >= FEWEST_PLAYS) else { return vec![Card::NotEnoughData] };
    let cover_of = |fits: &dyn Fn(&Track) -> bool| stats.tracks.iter().find(|song| fits(&song.item)).and_then(|song| song.item.artwork_url.clone());
    let song = stats.tracks.first();
    let cover = song.and_then(|song| song.item.artwork_url.clone());
    let minutes = stats.total_ms / 60_000;
    let mut cards = vec![Card::Intro { period: period.clone(), cover: cover.clone() }, Card::TotalMinutes { minutes, plays: stats.counted }];
    cards.extend(song.cloned().map(Card::TopSong));
    if stats.tracks.len() > 1 {
        cards.push(Card::TopSongs(stats.tracks.clone()));
    }
    if let Some(artist) = stats.artists.first() {
        let cover = cover_of(&|track| track.artists.iter().any(|other| other.name == artist.item.name));
        cards.push(Card::TopArtist { artist: artist.clone(), cover });
    }
    if stats.artists.len() > 1 {
        cards.push(Card::TopArtists(stats.artists.clone()));
    }
    if let Some(album) = stats.albums.first() {
        let cover = cover_of(&|track| track.album.as_ref().is_some_and(|other| album_key(other) == album_key(&album.item)));
        cards.push(Card::TopAlbum { album: album.clone(), cover });
    }
    let most = stats.by_hour.iter().copied().max().unwrap_or(0);
    if most > 0 {
        cards.push(Card::ListeningClock { by_hour: stats.by_hour, peak: stats.by_hour.iter().position(|ms| *ms == most).unwrap_or(0) });
    }
    if !stats.new_artists.is_empty() {
        cards.push(Card::NewArtists(stats.new_artists.clone()));
    }
    if stats.streak > 1 {
        cards.push(Card::Streak(stats.streak));
    }
    cards.extend(stats.change_percent.map(Card::Comparison));
    cards.push(Card::Summary {
        period: period.clone(),
        minutes,
        song: song.map(|song| song.item.title.clone()),
        artist: stats.artists.first().map(|artist| artist.item.name.clone()),
        cover,
    });
    cards
}

/// The Wrapped Home offers today: on 1 January last year's, on the 1st last month's, on Mondays last week's.
pub fn offered(now: i64, zone: &jiff::tz::TimeZone) -> Option<Period> {
    let today = |kind| Period::containing(kind, now, zone.clone());
    let (year, month, week) = (today(PeriodKind::Year), today(PeriodKind::Month), today(PeriodKind::Week));
    let starts_today = |period: &Period| period.starts_on_the_day_of(now);
    [year, month, week].iter().find(|period| starts_today(period)).map(Period::previous)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use blossom_sources::{SourceKind, TrackId};
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::*;
    use crate::op::PlayEvent;
    use crate::stats::compute;

    fn at(month: i8, day: i8, hour: i8) -> i64 {
        date(2026, month, day).at(hour, 0, 0, 0).to_zoned_datetime(london()).unwrap().timestamp().as_millisecond()
    }

    fn london() -> TimeZone {
        TimeZone::get("Europe/London").unwrap()
    }

    fn week() -> Period {
        Period::containing(PeriodKind::Week, at(11, 17, 12), london())
    }

    fn plays(count: usize, albums: bool) -> Vec<PlayEvent> {
        let track = |i: usize| Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{i}")),
            title: format!("Song {i}"),
            artists: vec![ArtistRef::named(format!("Artist {}", i % 3))],
            album: albums.then(|| AlbumRef { id: None, title: format!("Album {}", i % 2) }),
            duration_ms: 200_000,
            artwork_url: None,
            explicit: false,
        };
        let play = |i: usize| PlayEvent { id: format!("p{i}"), track: track(i % 4), started_at: at(11, 16 + (i % 7) as i8, 10 + (i % 10) as i8), played_ms: 180_000, counted: true, device_id: "d".into() };
        (0..count).map(play).collect()
    }

    fn story(count: usize, albums: bool, before: i64) -> Vec<Card> {
        deck(&week(), Some(&compute(&week(), &plays(count, albums), &HashMap::new(), before)))
    }

    #[test]
    fn too_few_plays_are_no_story() {
        assert_eq!(story(3, true, 0), [Card::NotEnoughData]);
        assert_eq!(deck(&week(), None), [Card::NotEnoughData]);
    }

    #[test]
    fn the_cards_come_in_their_order() {
        use Card::*;
        let cards = story(30, true, 60 * 60_000);
        assert!(
            matches!(
                cards.as_slice(),
                [Intro { .. }, TotalMinutes { minutes: 90, plays: 30 }, TopSong(_), TopSongs(_), TopArtist { .. }, TopArtists(_), TopAlbum { .. }, ListeningClock { .. }, NewArtists(_), Streak(7), Comparison(_), Summary { .. }]
            ),
            "{cards:?}"
        );
    }

    #[test]
    fn what_there_is_nothing_for_is_left_out() {
        assert!(!story(30, false, 0).iter().any(|card| matches!(card, Card::TopAlbum { .. } | Card::Comparison(_))));
    }

    #[test]
    fn home_offers_what_ended_yesterday() {
        let offered = |month, day| super::offered(at(month, day, 9), &london()).map(|period| period.label());
        assert_eq!(offered(1, 1).as_deref(), Some("2025"));
        assert_eq!(offered(6, 1).as_deref(), Some("May 2026"), "a Monday as well");
        assert_eq!(offered(11, 23).as_deref(), Some("16–22 Nov 2026"));
        assert_eq!(offered(11, 24), None);
    }
}
