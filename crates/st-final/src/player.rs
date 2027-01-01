use std::time::Duration;

use st_beside::back::{Back, Comes, Counts};
use tracing::{info, warn};

use crate::diary::Diary;
use crate::line::Next;
use crate::{News, Output, Screen};

/// Longer than a card needs for anything.
const HANGS: Duration = Duration::from_secs(10);

/// Turns what comes into what is seen and heard, slot after slot.
pub struct Player {
    since_ms: u64,
    /// So many slots passed. The number that the clock of the computer gives them leaps when the clock is set.
    slot: i64,
    output: Output,
    screen: Screen,
    counts: Counts,
    fault_at_ms: u64,
    diary: Diary,
}

impl Player {
    /// It begins now, in ms since 1970.
    pub fn new(since_ms: u64, screen: Screen) -> Self {
        Self {
            since_ms,
            slot: 0,
            output: Output::default(),
            screen,
            counts: Counts::default(),
            fault_at_ms: 0,
            diary: Diary::default(),
        }
    }

    /// Everything that came until now. So many slots were `missed` since the last turn: they are over, and have their turns
    /// before the one that begins now.
    pub fn hear(&mut self, missed: u64, news: impl Iterator<Item = News>) {
        let next = Next { first: self.slot, now: self.slot + missed as i64 };
        if missed != 0 {
            self.output.held_up(next);
        }
        for news in news {
            match news {
                News::Engine => self.output.engine_begins(),
                News::Written(written) => self.output.written(next, written),
                News::Begins(run) => self.output.begins(run),
                News::Came(run, packet) => self.output.came(next, run, packet),
            }
        }
    }

    /// What there is in the next slot, which begins at `due`, in ns since 1970.
    pub fn turn(&mut self, due: i64) -> Back {
        self.output.damaged(self.screen.damaged());
        let turn = self.output.turn(self.slot, self.screen.looks());
        self.slot += 1;
        let (comes, counts) = (turn.comes, turn.counts);
        if comes == Comes::No {
            self.screen.ends();
        } else {
            self.screen.show(turn.pictures, turn.fresh, due);
        }
        if std::mem::replace(&mut self.counts, counts).faults() < counts.faults() {
            self.fault_at_ms = (due / 1_000_000) as u64;
        }
        match self.diary.comes(comes) {
            Some(what) if comes == Comes::No => warn!("{what}"),
            Some(what) => info!("{what}"),
            None => {}
        }
        if let Some(what) = self.diary.faults(counts) {
            warn!("{what}");
        }
        let sound = if comes == Comes::No { Vec::new() } else { turn.sound.into() };
        let (since_ms, fault_at_ms) = (self.since_ms, self.fault_at_ms);
        Back { since_ms, at_ns: due, comes, counts, fault_at_ms, sound }
    }

    /// Whether the picture can go on. When it cannot, only a new program can.
    pub fn is_well(&self) -> bool {
        self.screen.is_well(HANGS)
    }
}
