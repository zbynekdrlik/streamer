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
    pub comes: Comes,
    pub counts: Counts,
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
    /// Those that never came.
    pub missing: u64,
    /// Those that came after their time.
    pub late: u64,
    /// Those that could not be decoded whole. Nobody knows it of those that nobody looked at.
    pub damaged: u64,
    /// How long there was no sound where there should have been some, in samples.
    pub silent: u64,
}

impl Counts {
    /// What was counted after it, too.
    pub fn add(&mut self, more: Self) {
        self.pictures += more.pictures;
        self.missing += more.missing;
        self.late += more.late;
        self.damaged += more.damaged;
        self.silent += more.silent;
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
        let Counts { pictures, missing, late, damaged, silent } = self.counts;
        let counts = [pictures, missing, late, damaged, silent].into_iter().flat_map(u64::to_be_bytes);
        let since = self.since_ms.to_be_bytes();
        [kind].into_iter().chain(since).chain(counts).chain(bytes_of(&self.sound)).collect()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let comes = match kind {
            NO => Comes::No,
            FROM_ENGINE => Comes::FromEngine,
            FROM_RESTREAMER => Comes::FromRestreamer,
            _ => return None,
        };
        let (since, rest) = rest.split_first_chunk()?;
        let (counts, sound) = rest.split_first_chunk::<40>()?;
        let (counts, _) = counts.as_chunks();
        let [pictures, missing, late, damaged, silent] =
            std::array::from_fn(|n| u64::from_be_bytes(counts[n]));
        let counts = Counts { pictures, missing, late, damaged, silent };
        Some(Self { since_ms: u64::from_be_bytes(*since), comes, counts, sound: frames_of(sound)? })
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
    fn a_slot_is_heard_as_it_was_said() {
        let counts = Counts { pictures: u64::MAX, missing: 2, late: 3, damaged: 4, silent: 5 };
        for comes in [Comes::No, Comes::FromEngine, Comes::FromRestreamer] {
            for sound in [vec![], vec![[0.5, -0.25]; 1600]] {
                let back = Back { since_ms: 7, comes, counts, sound };
                let bytes = back.to_bytes();
                assert_eq!(Back::from_bytes(bytes[0], &bytes[1..]), Some(back));
            }
        }
    }

    #[test]
    fn what_is_no_slot_is_refused() {
        assert_eq!(Back::from_bytes(4, &[0; 48]), None);
        for wrong in [0, 47, 49, 52] {
            assert_eq!(Back::from_bytes(NO, &vec![0; wrong]), None, "{wrong} bytes");
        }
    }
}
