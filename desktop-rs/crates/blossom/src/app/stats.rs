// SPDX-License-Identifier: AGPL-3.0-or-later
//! `StatsViewModel`: which period the stats are about, and reading them.

use std::rc::Rc;

use blossom_library::op::now_ms;
use blossom_library::stats::{Period, PeriodKind, PeriodStats};
use blossom_shell::model::{Destination, Page, Stats};

use super::App;

pub(super) struct Shown {
    period: Period,
    stats: Option<Rc<PeriodStats>>,
}

fn now(kind: PeriodKind) -> Period {
    Period::containing(kind, now_ms(), jiff::tz::TimeZone::system())
}

impl Default for Shown {
    fn default() -> Self {
        Self { period: now(PeriodKind::Week), stats: None }
    }
}

impl App {
    /// Reads them again if they are on screen.
    pub(super) fn read_stats(&mut self) {
        if *self.navigator.current() == Destination::Top(Page::Stats) {
            let period = self.stats.period.clone();
            self.stats.stats = self.with_library(|library| library.stats(&period)).flatten().map(Rc::new);
            self.version += 1;
        }
    }

    pub(super) fn stats_of(&mut self, kind: PeriodKind) {
        self.stats.period = now(kind);
        self.read_stats();
    }

    pub(super) fn step_stats(&mut self, by: i32) {
        let to = if by < 0 { self.stats.period.previous() } else { self.stats.period.next() };
        // There is nothing to see in the future.
        if to.start() <= now_ms() {
            self.stats.period = to;
            self.read_stats();
        }
    }

    pub(super) fn stats_page(&self) -> Stats {
        let Shown { period, stats } = &self.stats;
        Stats { kind: period.kind, label: period.label().into(), has_next: period.next().start() <= now_ms(), stats: stats.clone(), wrapped: blossom_shell::wrapped::open(period) }
    }
}
