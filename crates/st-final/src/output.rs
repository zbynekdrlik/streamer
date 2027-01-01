use std::ops::Range;
use std::sync::Arc;

use st_beside::back::{Comes, Counts};
use st_beside::written::Written;
use st_send::{Packet, Picture};
use st_sound::{Frame, PICTURE};

use crate::line::{DELAY, GONE, Line, Next};

/// So many slots restreamer may take from the beginning of a broadcast until something of it comes back, 3 s.
pub const PATIENCE: i64 = 90;

/// What goes out.
///
/// While nothing is broadcast, that is what the encoders of the engine write. In a broadcast only what restreamer gives
/// back counts, because that is what it sends on. Until it gives something the other one goes on for a moment, and never
/// again in this broadcast: a good picture while nothing goes out would be worse than none.
#[derive(Default)]
pub struct Output {
    engine: Line,
    restreamer: Line,
    /// The broadcast that is wanted, and since which slot.
    run: Option<u64>,
    since: i64,
    /// When restreamer gave something of it back for the last time.
    came: Option<i64>,
    /// What the decoder got the last time. A new connection begins with a key picture.
    knows: Option<Way>,
    /// The slots for which this program had no time the last time, and until which one nobody knows whether anything comes
    /// late because of them.
    unseen: Range<i64>,
    unsure: i64,
    /// So many slots were seen since the last one in which restreamer gave a picture.
    without: u64,
    counts: Counts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Engine,
    Restreamer,
}

/// What a slot has.
#[derive(Debug)]
pub struct Turn {
    pub comes: Comes,
    /// Since the beginning.
    pub counts: Counts,
    /// Silence while nothing comes.
    pub sound: [Frame; PICTURE],
    /// What is to be decoded, one after the other. Only the last one is to be seen. A key picture begins anew.
    pub pictures: Vec<Arc<Picture>>,
    /// So many of them, the last ones, belong to this slot. The decoder needs the others for these.
    pub fresh: usize,
}

impl Output {
    /// The engine is there, and not the one from before.
    pub fn engine_begins(&mut self) {
        self.engine = Line::default();
    }

    /// This program had no time for some slots. What comes late because of that is no fault of the output.
    pub fn held_up(&mut self, next: Next) {
        self.unseen = next.first..next.now;
        let slots = next.now - next.first;
        self.counts.unseen += slots as u64;
        // Nobody waited for restreamer then. Once it was waited for long enough, that is over.
        if self.waits(next.first) {
            self.since += slots;
        }
        // What waits for its time outlasts a short one. One that misses a slot again and again would else never see a fault.
        if slots >= DELAY / 2 {
            self.unsure = next.now + DELAY;
        }
    }

    /// Whether restreamer may still need some time until it gives the first of this broadcast.
    fn waits(&self, slot: i64) -> bool {
        self.came.is_none() && slot - self.since < PATIENCE
    }

    /// The engine wrote something.
    pub fn written(&mut self, next: Next, Written { run, packet }: Written) {
        let run = run.map(|it| it.number);
        if run != self.run {
            self.ends();
            (self.run, self.since, self.came) = (run, next.now, None);
        }
        self.engine.take(next, packet);
    }

    /// Restreamer begins to give back this broadcast, from a key picture on. It does so again when the connection was lost.
    pub fn begins(&mut self, run: u64) {
        if self.run == Some(run) {
            self.ends();
        }
    }

    /// Nothing more comes over the last connection. What it did not give is in no gap between two of its pictures.
    fn ends(&mut self) {
        if std::mem::take(&mut self.restreamer).shown().is_some() {
            self.counts.missing += self.without;
        }
    }

    /// Restreamer gave this back of a broadcast.
    pub fn came(&mut self, next: Next, run: u64, packet: Packet) {
        if self.run == Some(run) {
            self.restreamer.take(next, packet);
        }
    }

    /// The next slot, one after the other. Nobody gets pictures while nobody is there who `looks`.
    pub fn turn(&mut self, slot: i64, looks: bool) -> Turn {
        let mut sounds = [[[0.0; 2]; PICTURE]; 2];
        let [of_engine, of_restreamer] = &mut sounds;
        let counted = [self.engine.turn(slot, of_engine), self.restreamer.turn(slot, of_restreamer)];
        let is_seen = !self.unseen.contains(&slot);
        let is_new = self.restreamer.shown() == Some(slot);
        self.without = if is_new { 0 } else { self.without + u64::from(is_seen) };
        self.came = self.restreamer.shown().or(self.came);
        let way = if self.run.is_none() || self.waits(slot) { Way::Engine } else { Way::Restreamer };
        let (line, comes, shown, n) = match way {
            Way::Engine => (&self.engine, Comes::FromEngine, self.engine.shown(), 0),
            Way::Restreamer => (&self.restreamer, Comes::FromRestreamer, self.came, 1),
        };
        let is_there = shown.is_some_and(|shown| slot - shown < GONE);
        // An engine that is not there has nothing to lose. A broadcast has.
        if is_there || way == Way::Restreamer {
            let mut counted = counted[n];
            if line.shown().is_none() && is_seen {
                counted.missing += 1;
                counted.silent += PICTURE as u64;
            }
            if slot < self.unsure {
                (counted.late, counted.silent) = (0, 0);
            }
            self.counts.add(counted);
        }
        let comes = if is_there { comes } else { Comes::No };
        let (pictures, fresh) = match is_there && looks {
            true => line.pictures(self.knows == Some(way)),
            false => (&[][..], 0),
        };
        let pictures = pictures.to_vec();
        self.knows = (is_there && looks).then_some(way);
        Turn { comes, counts: self.counts, sound: sounds[n], pictures, fresh }
    }

    /// The decoder says that one was not whole.
    pub fn damaged(&mut self, pictures: u64) {
        self.counts.damaged += pictures;
    }
}
