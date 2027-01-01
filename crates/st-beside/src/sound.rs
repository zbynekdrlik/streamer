//! What goes out and the preview, to hear: `streamer-server` measures it for the page and lets people listen, and
//! `streamer-ndi` sends the first of them over the network.

use tokio::sync::broadcast;

use crate::wire::{bytes_of, frames_of};
use crate::{Live, Said};

/// So many slots may wait for a listener. Whoever is slower misses some.
const WAIT: usize = 8;

/// What there was to hear in a slot, left and right, 48,000 a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// The one in which it goes out. They go up by one. More than that is missing between two of them.
    pub slot: i64,
    /// What goes out.
    pub program: Vec<[f32; 2]>,
    /// Of the same length.
    pub preview: Vec<[f32; 2]>,
}

impl Heard {
    /// When its slot begins, in ns since 1970. The picture of the preview that belongs to it says the same.
    pub fn at_ns(&self) -> i64 {
        begins_ns(self.slot)
    }
}

/// When a slot begins, in ns since 1970. The grid counts in steps of 100 ns.
pub fn begins_ns(slot: i64) -> i64 {
    (slot * 10_000_000).div_euclid(30) * 100
}

const HEARD: u8 = 1;

impl Said for Heard {
    fn to_bytes(&self) -> Vec<u8> {
        let head = [&[HEARD], &self.slot.to_be_bytes()[..]].concat();
        head.into_iter().chain(bytes_of(&self.program)).chain(bytes_of(&self.preview)).collect()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind != HEARD {
            return None;
        }
        let (slot, both) = rest.split_first_chunk()?;
        let mut program = frames_of(both)?;
        if !program.len().is_multiple_of(2) {
            return None;
        }
        let preview = program.split_off(program.len() / 2);
        Some(Self { slot: i64::from_be_bytes(*slot), program, preview })
    }
}

/// Where the engine puts what there is to hear.
pub type Sounds = Live<Heard>;

/// For `streamer-server` and `streamer-ndi`.
pub fn sounds() -> Sounds {
    broadcast::channel(WAIT).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_has_its_time() {
        let heard = |slot| Heard { slot, program: vec![], preview: vec![] };
        // The last one is on 1.1.2027.
        let at = [0, 1, 2, 30, 53_961_000_001].map(|slot| heard(slot).at_ns());
        assert_eq!(at, [0, 33_333_300, 66_666_600, 1_000_000_000, 1_798_700_000_033_333_300]);
    }

    #[test]
    fn a_slot_is_heard_as_it_was_said() {
        for frames in [0, 1, 1600] {
            let sound = |level: f32| (0..frames).map(|n| [level, n as f32]).collect::<Vec<_>>();
            let heard = Heard { slot: -5, program: sound(0.5), preview: sound(-0.25) };
            let bytes = heard.to_bytes();
            assert_eq!(Heard::from_bytes(bytes[0], &bytes[1..]), Some(heard));
        }
    }

    #[test]
    fn what_is_no_slot_is_refused() {
        let slot = [0; 8];
        assert_eq!(Heard::from_bytes(2, &slot), None);
        for wrong in [&slot[..7], &[slot; 2].concat(), &[0; 8 + 12]] {
            assert_eq!(Heard::from_bytes(HEARD, wrong), None, "{} bytes", wrong.len());
        }
    }
}
