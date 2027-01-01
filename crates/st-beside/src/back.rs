//! The output as a viewer gets it, which `streamer-final` decodes again: `streamer-server` lets people hear it, and says
//! how it goes.

use tokio::sync::broadcast;

use crate::wire::{bytes_of, frames_of};
use crate::{Live, Said};

/// So many slots may wait for a listener. Whoever is slower misses some.
const WAIT: usize = 8;

/// What came back in a slot. They come 30 times a second, also while nothing comes back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Back {
    /// When the program began, in ms since 1970.
    pub since_ms: u64,
    /// When the slot begins, in ns since 1970. The picture that is shown in it says the same.
    pub at_ns: i64,
    pub comes: Comes,
    pub counts: Counts,
    /// When the last fault was, in ms since 1970. 0 without one.
    pub fault_at_ms: u64,
    /// What there was to hear, left and right, 48,000 a second. Empty while nothing comes back.
    pub sound: Vec<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Comes {
    /// Nothing does.
    #[default]
    No,
    /// Nothing is broadcast. This is what the encoders write.
    FromEngine,
    /// What restreamer took in.
    FromRestreamer,
}

/// Since the program began. Each is a fault that a viewer sees or hears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The pictures that came. The others do not count as such.
    pub pictures: u64,
    /// Those that never came. They are counted when the next one comes, or the next connection. Until a broadcast or a
    /// connection has given its first one, each slot has lost its picture.
    pub missing: u64,
    /// Those that came after their time.
    pub late: u64,
    /// Those that could not be decoded whole. Nobody knows it of those that nobody looked at.
    pub damaged: u64,
    /// How long there was no sound where there should have been some, in samples.
    pub silent: u64,
    /// The slots for which the program that looks had no time. Nobody knows what was in them, so they are no fault.
    pub unseen: u64,
}

impl Counts {
    /// It grows with each fault.
    pub fn faults(&self) -> u64 {
        self.missing + self.late + self.damaged + self.silent_ms()
    }

    pub fn silent_ms(&self) -> u64 {
        self.silent / 48
    }

    /// What was counted after it, too.
    pub fn add(&mut self, more: Self) {
        self.pictures += more.pictures;
        self.missing += more.missing;
        self.late += more.late;
        self.damaged += more.damaged;
        self.silent += more.silent;
        self.unseen += more.unseen;
    }
}

const NO: u8 = 1;
const FROM_ENGINE: u8 = 2;
const FROM_RESTREAMER: u8 = 3;

impl Said for Back {
    fn to_bytes(&self) -> Vec<u8> {
        let kind = match self.comes {
            Comes::No => NO,
            Comes::FromEngine => FROM_ENGINE,
            Comes::FromRestreamer => FROM_RESTREAMER,
        };
        let Counts { pictures, missing, late, damaged, silent, unseen } = self.counts;
        let counts =
            [pictures, missing, late, damaged, silent, unseen].into_iter().flat_map(u64::to_be_bytes);
        let times = [self.since_ms.to_be_bytes(), self.at_ns.to_be_bytes(), self.fault_at_ms.to_be_bytes()];
        [kind]
            .into_iter()
            .chain(times.into_iter().flatten())
            .chain(counts)
            .chain(bytes_of(&self.sound))
            .collect()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let comes = match kind {
            NO => Comes::No,
            FROM_ENGINE => Comes::FromEngine,
            FROM_RESTREAMER => Comes::FromRestreamer,
            _ => return None,
        };
        let (since, rest) = rest.split_first_chunk()?;
        let (at, rest) = rest.split_first_chunk()?;
        let (fault_at, rest) = rest.split_first_chunk()?;
        let (counts, sound) = rest.split_first_chunk::<48>()?;
        let (counts, _) = counts.as_chunks();
        let [pictures, missing, late, damaged, silent, unseen] =
            std::array::from_fn(|n| u64::from_be_bytes(counts[n]));
        let counts = Counts { pictures, missing, late, damaged, silent, unseen };
        Some(Self {
            since_ms: u64::from_be_bytes(*since),
            at_ns: i64::from_be_bytes(*at),
            comes,
            counts,
            fault_at_ms: u64::from_be_bytes(*fault_at),
            sound: frames_of(sound)?,
        })
    }
}

/// Where `streamer-final` puts it.
pub type Backs = Live<Back>;

/// For `streamer-server`.
pub fn backs() -> Backs {
    broadcast::channel(WAIT).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_counts_when_it_is_told() {
        let counts = Counts { pictures: 9, missing: 1, late: 2, damaged: 4, silent: 8 * 48 - 1, unseen: 9 };
        assert_eq!((counts.silent_ms(), counts.faults()), (7, 14));
        assert_eq!(Counts { silent: 47, ..Counts::default() }.faults(), 0);
    }

    #[test]
    fn a_slot_is_heard_as_it_was_said() {
        let counts = Counts { pictures: u64::MAX, missing: 2, late: 3, damaged: 4, silent: 5, unseen: 6 };
        for comes in [Comes::No, Comes::FromEngine, Comes::FromRestreamer] {
            for sound in [vec![], vec![[0.5, -0.25]; 1600]] {
                let back =
                    Back { since_ms: 7, at_ns: -8, comes, counts, fault_at_ms: 9, unseen_at_ms: 10, sound };
                let bytes = back.to_bytes();
                assert_eq!(Back::from_bytes(bytes[0], &bytes[1..]), Some(back));
            }
        }
    }

    #[test]
    fn what_is_no_slot_is_refused() {
        assert_eq!(Back::from_bytes(4, &[0; 80]), None);
        for wrong in [0, 7, 15, 23, 31, 79, 81, 84] {
            assert_eq!(Back::from_bytes(NO, &vec![0; wrong]), None, "{wrong} bytes");
        }
    }
}
