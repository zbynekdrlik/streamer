use std::collections::VecDeque;
use std::sync::Arc;

use st_beside::back::Counts;
use st_send::{Packet, Picture, Sound};
use st_sound::{Frame, PICTURE};

use crate::ear::Ear;
use crate::track::Track;

/// So many slots each piece waits for its time, 0.2 s. A hiccup on the way that is shorter is none to a viewer, so nobody
/// sees it here either. For the sound it is [`SOUND`] less.
pub const DELAY: i64 = 6;

/// So many slots after something was late the time is taken anew, from what was the earliest since then, when more was late
/// so long after the first. Else that was a hiccup, and the time was right. It is taken anew, too, when for so many slots
/// all of it comes so much earlier. Sound comes up to so many slots after the picture of its slot, and is late before that
/// is.
const ALWAYS: i64 = 60;
const AGAIN: i64 = 30;
const EARLY: i64 = 3;
const SOUND: i64 = 2;

/// So many slots after the first picture it is known how long the way takes. What waited somewhere comes all at once, and
/// the last one of it is the one in time. Sound that did not come until then is missing.
const SETTLES: i64 = 30;

/// After so many slots without a picture nothing comes any more.
pub const GONE: i64 = 90;

/// Which slots can show what comes now.
#[derive(Clone, Copy, Debug)]
pub struct Next {
    /// The first of them. What was due before it is late.
    pub first: i64,
    /// The newest. The ones before it are over already when this program was held up, and nobody knows in which of them it
    /// came.
    pub now: i64,
}

/// One of the ways on which the output comes, from a key picture on.
pub struct Line {
    /// The pictures whose time has not come.
    waits: VecDeque<Arc<Picture>>,
    ear: Ear,
    track: Track,
    /// The picture `n` is shown in the slot `n + shift`. Once something was shown so, it stays, so that what comes
    /// unevenly is shown evenly.
    shift: Option<i64>,
    /// The slot in which the first picture was shown with it, and whether it is known how long the way takes.
    begun: Option<i64>,
    is_settled: bool,
    /// The last picture that was shown, and the slot in which that was.
    shown: Option<(i64, i64)>,
    /// Some came late, not long ago.
    late: Option<Late>,
    /// Since which slot all of them come early.
    early: Option<i64>,
    /// Since the last turn.
    counts: Counts,
    /// What a decoder needs for the picture that is shown now: the last key picture and what was shown after it.
    group: Vec<Arc<Picture>>,
    /// So many of these are new since the turn before.
    fresh: usize,
}

struct Late {
    /// The slot in which the first one came.
    since: i64,
    /// The least shift that would have been enough for one that came since then.
    least: i64,
    /// One came so much later that it is no part of the same hiccup.
    is_again: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            waits: VecDeque::new(),
            ear: Ear::new(),
            track: Track::default(),
            shift: None,
            begun: None,
            is_settled: false,
            shown: None,
            late: None,
            early: None,
            counts: Counts::default(),
            group: Vec::new(),
            fresh: 0,
        }
    }
}

impl Line {
    /// Something came.
    pub fn take(&mut self, next: Next, packet: Packet) {
        match packet {
            Packet::Picture(picture) => self.picture(next, picture),
            Packet::Sound(Sound { at, data }) => {
                if let Some(frames) = self.ear.hear(data) {
                    self.track.write(at, frames);
                }
            }
        }
    }

    fn picture(&mut self, next: Next, picture: Picture) {
        let place = picture.slot;
        let mut last = self.waits.back().map(|it| it.slot).or(self.shown.map(|(place, _)| place));
        // Whoever counts them began anew. The engine does it when its clock was set. A restreamer ends the connection first.
        if picture.is_key && last.is_some_and(|last| place < last) {
            *self = Self { counts: self.counts, ..Self::default() };
            last = None;
        }
        // Nobody can decode what is before the first key picture.
        if !last.map_or(picture.is_key, |last| place > last) {
            return;
        }
        self.time(next, place);
        self.waits.push_back(Arc::new(picture));
    }

    /// Finds the slot for what came now, and sees whether that is over.
    fn time(&mut self, next: Next, place: i64) {
        let wish = next.now + DELAY - place;
        let shift = self.shift.unwrap_or(wish);
        let ahead = if self.begun.is_some() { place + shift - next.first } else { DELAY };
        self.counts.late += u64::from(ahead < 0);
        let is_always = |since| next.now - since >= ALWAYS;
        let longer = match self.late.take_if(|late| is_always(late.since)) {
            Some(Late { least, is_again: true, .. }) => Some(least.min(wish)),
            _ => None,
        };
        let is_late = ahead < SOUND;
        if let Some(late) = &mut self.late {
            late.least = late.least.min(wish);
            late.is_again |= is_late && next.now - late.since >= AGAIN;
        } else if is_late {
            self.late = Some(Late { since: next.now, least: wish, is_again: false });
        }
        self.early = (shift - wish >= EARLY).then(|| self.early.unwrap_or(next.now));
        let other = longer.or(self.early.is_some_and(is_always).then_some(wish));
        self.shift = Some(if let Some(other) = other {
            (self.begun, self.late, self.early) = (Some(next.now), None, None);
            self.is_settled = false;
            other
        } else if self.is_settled {
            shift
        } else {
            shift.min(wish)
        });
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
            self.begun.get_or_insert(slot);
            if picture.is_key {
                self.group.clear();
                self.fresh = 0;
            }
            self.group.push(picture);
            self.fresh += 1;
        }
        if self.begun.is_some_and(|begun| slot - begun == SETTLES) {
            self.is_settled = true;
            self.track.begins();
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
    /// what is new. Only the last one is to be seen. Also says how many of them are new.
    pub fn pictures(&self, knows: bool) -> (&[Arc<Picture>], usize) {
        let old = if knows { self.group.len() - self.fresh } else { 0 };
        (&self.group[old..], self.fresh)
    }
}
