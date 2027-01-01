use std::time::Duration;

use st_beside::back::{Back, Comes, Counts};
use tracing::{info, warn};

use crate::{News, Output, Screen};

/// Slots in a second.
const SECOND: u64 = 30;

/// Longer than a card needs for anything.
const HANGS: Duration = Duration::from_secs(10);

/// Turns what comes into what is seen and heard, slot after slot.
pub struct Player {
    since_ms: u64,
    output: Output,
    screen: Screen,
    comes: Comes,
    /// What the log knows.
    told: Counts,
    turns: u64,
}

impl Player {
    /// It begins now, in ms since 1970.
    pub fn new(since_ms: u64, screen: Screen) -> Self {
        let told = Counts::default();
        Self { since_ms, output: Output::default(), screen, comes: Comes::No, told, turns: 0 }
    }

    /// What there is in a slot, which begins at `due`, in ns since 1970, with all that came until then. The slots come one
    /// after the other.
    pub fn turn(&mut self, slot: i64, due: i64, news: impl Iterator<Item = News>) -> Back {
        for news in news {
            match news {
                News::Engine => self.output.engine_begins(),
                News::Written(written) => self.output.written(slot, written),
                News::Begins(run) => self.output.begins(run),
                News::Came(run, packet) => self.output.came(slot, run, packet),
            }
        }
        self.output.damaged(self.screen.damaged());
        let turn = self.output.turn(slot, self.screen.looks());
        let (comes, counts) = (turn.comes, turn.counts);
        if comes == Comes::No {
            self.screen.ends();
        } else {
            self.screen.show(turn.pictures, due);
        }
        self.tell(comes, counts);
        let sound = if comes == Comes::No { Vec::new() } else { turn.sound.into() };
        Back { since_ms: self.since_ms, comes, counts, sound }
    }

    /// Whether the picture can go on. When it cannot, only a new program can.
    pub fn is_well(&self) -> bool {
        self.screen.is_well(HANGS)
    }

    /// What is new for the log, a fault once a second at most.
    fn tell(&mut self, comes: Comes, counts: Counts) {
        if std::mem::replace(&mut self.comes, comes) != comes {
            match comes {
                Comes::No => warn!("nothing of the output comes"),
                Comes::FromEngine => info!("the output is what the engine writes, nothing is broadcast"),
                Comes::FromRestreamer => info!("the output is what restreamer gives back"),
            }
        }
        self.turns += 1;
        if !self.turns.is_multiple_of(SECOND) {
            return;
        }
        let before = std::mem::replace(&mut self.told, counts);
        let Counts { missing, late, silent, .. } = counts;
        let (missing, late) = (missing - before.missing, late - before.late);
        let silent = (silent - before.silent) / 48;
        if missing + late + silent > 0 {
            warn!(
                "the output has faults: {missing} pictures missing, {late} late, {silent} ms without sound"
            );
        }
    }
}
