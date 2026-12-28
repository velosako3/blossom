// SPDX-License-Identifier: AGPL-3.0-or-later
//! `StatsScreen`: a week, a month or a year of listening. Names of months and days are English, like all the texts.

use std::rc::Rc;

use blossom_library::stats::{PeriodKind, PeriodStats};
use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, button, chip, list_entry};
use blossom_ui::icons;
use blossom_ui::text::{BODY_LARGE, HEADLINE_LARGE, LABEL_SMALL, PLAIN, TITLE_MEDIUM, Type};
use blossom_ui::theme::{Colors, RADIUS_FULL, RADIUS_LARGE};
use blossom_ui::view::{Align, Kind, View, artwork, centered, column, icon, row, text};

use crate::model::{Message, Stats};
use crate::screens::{cover, fill, scrolling};
use crate::strings::stats as s;

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const GAP: f32 = 16.0;
const MOST_NEW: usize = 12;

/// One row of the page.
#[derive(Clone, Copy)]
enum Part {
    Title,
    Kinds,
    Period,
    Empty,
    Total,
    Songs,
    Artists,
    Albums,
    Clock,
    Days,
    New,
    Streak,
    Open,
}

pub fn stats(state: &Stats, version: u64, colors: &Colors) -> View<Message> {
    let mut parts = vec![Part::Title, Part::Kinds, Part::Period];
    match &state.stats {
        None => parts.push(Part::Empty),
        Some(stats) => {
            let shown = [
                (Part::Total, true),
                (Part::Songs, !stats.tracks.is_empty()),
                (Part::Artists, !stats.artists.is_empty()),
                (Part::Albums, !stats.albums.is_empty()),
                (Part::Clock, true),
                (Part::Days, true),
                (Part::New, !stats.new_artists.is_empty()),
                (Part::Streak, stats.streak > 1),
                (Part::Open, true),
            ];
            parts.extend(shown.into_iter().filter(|(_, shown)| *shown).map(|(part, _)| part));
        }
    }
    let (state, colors) = (state.clone(), *colors);
    scrolling(version, GAP, 12.0, parts.len(), move |i| {
        let part = match (parts[i], &state.stats) {
            (Part::Title, _) => text(s::STATS_TITLE, HEADLINE_LARGE, colors.on_surface),
            (Part::Kinds, _) => kinds(state.kind, &colors),
            (Part::Period, _) => period(&state, &colors),
            (Part::Open, _) => row(vec![button(s::STATS_OPEN_WRAPPED, None, true, true, &colors, Message::Open(state.wrapped.clone()))]),
            (part, Some(stats)) => loaded(part, stats, &colors),
            (_, None) => empty(state.kind, &colors),
        };
        part.weight(1.0).max_width(900.0)
    })
}

fn kinds(now: PeriodKind, colors: &Colors) -> View<Message> {
    let kind = |kind, label| chip(label, None, kind == now, colors, Message::StatsOf(kind));
    row(vec![kind(PeriodKind::Week, s::STATS_WEEK), kind(PeriodKind::Month, s::STATS_MONTH), kind(PeriodKind::Year, s::STATS_YEAR)]).gap(8.0)
}

fn period(state: &Stats, colors: &Colors) -> View<Message> {
    let step = |icon, name, message| IconButton::new(icon, name, colors.on_surface, message).size(40.0, 22.0);
    let next = IconButton { enabled: state.has_next, ..step(icons::CHEVRON_RIGHT, s::STATS_NEXT, Message::StatsStep(1)) };
    let label = row(vec![text(state.label.clone(), TITLE_MEDIUM, colors.on_surface)]).weight(1.0).padding(12.0, 0.0);
    row(vec![step(icons::CHEVRON_LEFT, s::STATS_PREVIOUS, Message::StatsStep(-1)).view(), label, next.view()]).cross(Align::Center)
}

fn empty(kind: PeriodKind, colors: &Colors) -> View<Message> {
    let words = match kind {
        PeriodKind::Week => s::STATS_EMPTY_WEEK,
        PeriodKind::Month => s::STATS_EMPTY_MONTH,
        PeriodKind::Year => s::STATS_EMPTY_YEAR,
    };
    row(vec![text(words, BODY_LARGE, colors.on_surface_variant)]).padding(0.0, 32.0)
}

fn plays(count: usize) -> String {
    fill(if count == 1 { s::STATS_PLAYS_ONE } else { s::STATS_PLAYS_OTHER }, &[&count])
}

/// "12,345".
pub(crate) fn grouped(number: i64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn loaded(part: Part, stats: &PeriodStats, colors: &Colors) -> View<Message> {
    // The cover of the first of the top songs that fits.
    let cover_of = |fits: &dyn Fn(&blossom_sources::Track) -> bool| stats.tracks.iter().find(|song| fits(&song.item)).and_then(|song| cover(&song.item.artwork_url));
    match part {
        Part::Total => total(stats, colors),
        Part::Songs => top(s::STATS_TOP_SONGS, colors, stats.tracks.iter().map(|song| {
            let about = format!("{} · {}", song.item.artist_names(), plays(song.plays));
            (song.item.title.as_str().into(), about, cover(&song.item.artwork_url))
        }), 8.0),
        Part::Artists => top(s::STATS_TOP_ARTISTS, colors, stats.artists.iter().map(|artist| {
            let name = &artist.item.name;
            (name.as_str().into(), plays(artist.plays), cover_of(&|song| song.artists.iter().any(|artist| artist.name == *name)))
        }), RADIUS_FULL),
        Part::Albums => top(s::STATS_TOP_ALBUMS, colors, stats.albums.iter().map(|album| {
            let title = &album.item.title;
            (title.as_str().into(), plays(album.plays), cover_of(&|song| song.album.as_ref().is_some_and(|album| album.title == *title)))
        }), 8.0),
        Part::Clock => section(s::STATS_CLOCK, bars(&stats.by_hour, |hour| if hour % 6 == 0 { hour.to_string() } else { String::new() }, colors), colors),
        Part::Days => section(s::STATS_DAYS, bars(&stats.by_weekday, |day| DAYS[day].into(), colors), colors),
        Part::New => {
            let names = stats.new_artists.iter().take(MOST_NEW).map(|artist| chip(artist.name.as_str(), None, false, colors, Message::Nothing));
            section(s::STATS_NEW_ARTISTS, row(names.collect()).gap(8.0).wrapped(), colors)
        }
        Part::Streak => {
            let words = row(vec![text(fill(s::STATS_STREAK_OTHER, &[&stats.streak]), TITLE_MEDIUM, colors.on_surface)]).edges(8.0, 0.0, 0.0, 0.0);
            row(vec![icon(icons::LOCAL_FIRE_DEPARTMENT, 24.0, colors.accent), words]).cross(Align::Center)
        }
        Part::Title | Part::Kinds | Part::Period | Part::Empty | Part::Open => row(vec![]),
    }
}

fn total(stats: &PeriodStats, colors: &Colors) -> View<Message> {
    let muted = colors.on_surface_variant;
    let mut children = vec![
        // `fontSize = 44.sp` on top of the body style, which keeps its line height.
        text(grouped(stats.total_ms / 60_000), Type { weight: 700, size: 44.0, ..PLAIN }, colors.on_surface),
        text(s::STATS_MINUTES, PLAIN, muted),
        row(vec![text(plays(stats.counted), TITLE_MEDIUM, colors.on_surface)]).edges(0.0, 8.0, 0.0, 0.0),
    ];
    if let Some(change) = stats.change_percent {
        let (glyph, tint) = if change >= 0.0 { (icons::ARROW_UPWARD, colors.accent) } else { (icons::ARROW_DOWNWARD, muted) };
        let words = fill(s::STATS_VS_PREVIOUS, &[&format!("{}%", (change.abs() + 0.5).floor())]);
        let words = row(vec![text(words, PLAIN, muted)]).edges(4.0, 0.0, 0.0, 0.0);
        children.push(row(vec![icon(glyph, 18.0, tint), words]).cross(Align::Center).edges(0.0, 4.0, 0.0, 0.0));
    }
    column(children).padding(20.0, 20.0).glass(RADIUS_LARGE, false)
}

/// `TopList`: a place, a cover, a name and a line below it.
fn top(title: &'static str, colors: &Colors, rows: impl Iterator<Item = (Rc<str>, String, Option<Rc<str>>)>, radius: f32) -> View<Message> {
    let title = row(vec![text(title, TITLE_MEDIUM, colors.on_surface)]).edges(4.0, 0.0, 0.0, 4.0);
    let rows = rows.enumerate().map(|(i, (name, about, cover))| {
        let place = centered((i + 1).to_string(), TITLE_MEDIUM, colors.on_surface_variant).width(22.0);
        let leading = row(vec![place, row(vec![artwork(cover, radius, 24.0).size(44.0, 44.0)]).edges(6.0, 0.0, 0.0, 0.0)]).cross(Align::Center);
        let mut entry = list_entry(name, Some(about.into()), Some(leading), Vec::new(), false, colors);
        // Nothing to click.
        entry.look.fill = None;
        entry
    });
    column([title].into_iter().chain(rows).collect())
}

fn section(title: &'static str, content: View<Message>, colors: &Colors) -> View<Message> {
    column(vec![text(title, TITLE_MEDIUM, colors.on_surface), content.fill_width()]).padding(16.0, 16.0).gap(12.0).glass(RADIUS_LARGE, false)
}

pub(crate) fn bars(values: &[i64], label: impl Fn(usize) -> String, colors: &Colors) -> View<Message> {
    let labels = (0..values.len()).map(|i| centered(label(i), LABEL_SMALL, colors.on_surface_variant).weight(1.0));
    let rest: Rgba = colors.on_surface.with_alpha(0.25);
    let chart = View::new(Kind::Bars { values: values.into(), most: colors.accent, rest }).fill_width().height(96.0);
    column(vec![chart, row(labels.collect()).fill_width()])
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_get_commas() {
        assert_eq!([0, 999, 1_000, 1_234_567].map(super::grouped), ["0", "999", "1,000", "1,234,567"]);
    }
}
