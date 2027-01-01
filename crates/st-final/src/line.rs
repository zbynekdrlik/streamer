use std::collections::VecDeque;
use std::sync::Arc;

use st_beside::back::Counts;
use st_send::{Packet, Picture, Sound};
use st_sound::{Frame, PICTURE};

use crate::ear::Ear;
use crate::track::Track;

/// So many slots each piece waits for its time, 0.2 s. A hiccup on the way that is shorter is none to a viewer, so nobody
/// sees it here either.
pub const DELAY: i64 = 6;

/// What comes so much earlier than it used to is no hiccup: its time is taken anew.
const EARLY: i64 = 15;

/// So is that of what always comes late, after so many pictures.
const ALWAYS: u32 = 60;

/// After so many slots without a picture nothing comes any more.
pub const GONE: i64 = 90;

/// One of the ways on which the output comes, from a key picture on.
pub struct Line {
    /// The pictures whose time has not come.
    waits: VecDeque<Arc<Picture>>,
    ear: Ear,
    track: Track,
    /// The picture `n` is shown in the slot `n + shift`. Once something was shown so, it stays, so that what comes
    /// unevenly is shown evenly.
    shift: Option<i64>,
    is_settled: bool,
    /// The last picture that was shown, and the slot in which that was.
    shown: Option<(i64, i64)>,
    /// So many came late, one after the other.
    late: u32,
    /// Since the last turn.
    counts: Counts,
    /// What a decoder needs for the picture that is shown now: the last key picture and what was shown after it.
    group: Vec<Arc<Picture>>,
    /// So many of these are new since the turn before.
    fresh: usize,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            waits: VecDeque::new(),
            ear: Ear::new(),
            track: Track::default(),
            shift: None,
            is_settled: false,
            shown: None,
            late: 0,
            counts: Counts::default(),
            group: Vec::new(),
            fresh: 0,
        }
    }
}

impl Line {
    /// Something came, and `next` is the first slot that can show it.
    pub fn take(&mut self, next: i64, packet: Packet) {
        match packet {
            Packet::Picture(picture) => self.picture(next, picture),
            Packet::Sound(Sound { at, data }) => {
                if let Some(frames) = self.ear.hear(data) {
                    self.track.write(at, frames);
                }
            }
        }
    }

    fn picture(&mut self, next: i64, picture: Picture) {
        let place = picture.slot;
        let last = self.waits.back().map(|it| it.slot).or(self.shown.map(|(place, _)| place));
        // Nobody can decode what is before the first key picture.
        if !last.map_or(picture.is_key, |last| place > last) {
            return;
        }
        let wish = next + DELAY - place;
        let shift = self.shift.unwrap_or(wish);
        let is_late = self.is_settled && place + shift < next;
        self.counts.late += u64::from(is_late);
        self.late = if is_late { self.late + 1 } else { 0 };
        let is_early = wish < shift - EARLY;
        if self.late == ALWAYS || is_early {
            (self.shift, self.is_settled, self.late) = (Some(wish), false, 0);
        } else if !self.is_settled {
            // What waited somewhere comes at once, and the last one of it is the one in time.
            self.shift = Some(shift.min(wish));
        }
        self.waits.push_back(Arc::new(picture));
    }

    /// What a slot shows and lets hear, and what was counted since the last one. The slots come one after the other.
    pub fn turn(&mut self, slot: i64, sound: &mut [Frame; PICTURE]) -> Counts {
        sound.fill([0.0; 2]);
        self.fresh = 0;
        let Some(shift) = self.shift else { return Counts::default() };
        let due = slot - shift;
        while let Some(picture) = self.waits.pop_front_if(|it| it.slot <= due) {
            if let Some((last, _)) = self.shown {
                self.counts.missing += (picture.slot - last - 1) as u64;
            }
            self.counts.pictures += 1;
            self.shown = Some((picture.slot, slot));
            self.is_settled = true;
            if picture.is_key {
                self.group.clear();
                self.fresh = 0;
            }
            self.group.push(picture);
            self.fresh += 1;
        }
        if self.shown.is_some() {
            self.counts.silent += self.track.read(due * PICTURE as i64, sound);
        }
        std::mem::take(&mut self.counts)
    }

    /// The slot in which the last picture was shown.
    pub fn shown(&self) -> Option<i64> {
        self.shown.map(|(_, slot)| slot)
    }

    /// What a decoder has to get now: everything since the last key picture when it knows nothing of this way, and else
    /// what is new. Only the last one is to be seen.
    pub fn pictures(&self, knows: bool) -> &[Arc<Picture>] {
        let is_new = knows && self.fresh < self.group.len();
        if is_new { &self.group[self.group.len() - self.fresh..] } else { &self.group }
    }
}
