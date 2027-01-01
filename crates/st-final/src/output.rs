use std::sync::Arc;

use st_beside::back::{Comes, Counts};
use st_beside::written::Written;
use st_send::{Packet, Picture};
use st_sound::{Frame, PICTURE};

use crate::line::{GONE, Line};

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
    /// What the decoder got the last time, and how many connections there were until then.
    knows: Option<(Way, u64)>,
    connections: u64,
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
}

impl Output {
    /// The engine is there, and not the one from before.
    pub fn engine_begins(&mut self) {
        self.engine = Line::default();
        self.connections += 1;
    }

    /// The engine wrote something, and `next` is the first slot that can show it. The number of the broadcast for which
    /// restreamer is to be asked now.
    pub fn written(&mut self, next: i64, Written { run, packet }: Written) -> Option<u64> {
        if run != self.run {
            (self.run, self.since, self.came) = (run, next, None);
            self.restreamer = Line::default();
        }
        self.engine.take(next, packet);
        run
    }

    /// Restreamer begins to give back this broadcast, from a key picture on. It does so again when the connection was lost.
    pub fn begins(&mut self, run: u64) {
        if self.run == Some(run) {
            self.restreamer = Line::default();
            self.connections += 1;
        }
    }

    /// Restreamer gave this back of a broadcast.
    pub fn came(&mut self, next: i64, run: u64, packet: Packet) {
        if self.run == Some(run) {
            self.restreamer.take(next, packet);
        }
    }

    /// The next slot, one after the other. Nobody gets pictures while nobody is there who `looks`.
    pub fn turn(&mut self, slot: i64, looks: bool) -> Turn {
        let mut sounds = [[[0.0; 2]; PICTURE]; 2];
        let [of_engine, of_restreamer] = &mut sounds;
        let counted = [self.engine.turn(slot, of_engine), self.restreamer.turn(slot, of_restreamer)];
        self.came = self.restreamer.shown().or(self.came);
        let waits = self.came.is_none() && slot - self.since < PATIENCE;
        let way = if self.run.is_none() || waits { Way::Engine } else { Way::Restreamer };
        let (line, comes, shown, n) = match way {
            Way::Engine => (&self.engine, Comes::FromEngine, self.engine.shown(), 0),
            Way::Restreamer => (&self.restreamer, Comes::FromRestreamer, self.came, 1),
        };
        let is_there = shown.is_some_and(|shown| slot - shown < GONE);
        // An engine that is not there has nothing to lose. A broadcast has.
        if is_there || way == Way::Restreamer {
            self.counts.add(counted[n]);
            if line.shown().is_none() {
                self.counts.silent += PICTURE as u64;
            }
        }
        let comes = if is_there { comes } else { Comes::No };
        let id = (way, self.connections);
        let pictures = match is_there && looks {
            true => line.pictures(self.knows == Some(id)).to_vec(),
            false => Vec::new(),
        };
        self.knows = (is_there && looks).then_some(id);
        Turn { comes, counts: self.counts, sound: sounds[n], pictures }
    }

    /// The decoder says that one was not whole.
    pub fn damaged(&mut self, pictures: u64) {
        self.counts.damaged += pictures;
    }
}
