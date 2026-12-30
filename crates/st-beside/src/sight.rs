//! What goes out, to see, in the size of the sources: `streamer-ndi` sends it over the network.

use tokio::sync::broadcast;

use crate::{Live, Said};

/// So many pictures may wait for whoever takes them. Each is some 3 MB, and the newest one counts.
const WAIT: usize = 2;

/// What there is to see in a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The one in which it goes out.
    pub slot: i64,
    pub width: u32,
    pub height: u32,
    /// The brightness without gaps between the rows, and after it the colour in half as many rows, U and V in turns
    /// (NV12).
    pub pixels: Vec<u8>,
}

const SEEN: u8 = 1;

impl Said for Seen {
    fn to_bytes(&self) -> Vec<u8> {
        let [width, height] = [self.width, self.height].map(u32::to_be_bytes);
        [&[SEEN], &self.slot.to_be_bytes()[..], &width, &height, &self.pixels].concat()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind != SEEN {
            return None;
        }
        let (slot, rest) = rest.split_first_chunk()?;
        let (width, rest) = rest.split_first_chunk()?;
        let (height, pixels) = rest.split_first_chunk()?;
        let [width, height] = [width, height].map(|side| u32::from_be_bytes(*side));
        let is_whole = u64::from(width) * u64::from(height) * 3 == 2 * pixels.len() as u64;
        is_whole.then(|| Self { slot: i64::from_be_bytes(*slot), width, height, pixels: pixels.to_vec() })
    }
}

/// Where the engine puts what there is to see.
pub type Sights = Live<Seen>;

pub fn sights() -> Sights {
    broadcast::channel(WAIT).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_seen_as_it_was_said() {
        let seen = Seen { slot: -5, width: 4, height: 2, pixels: (0..12).collect() };
        let bytes = seen.to_bytes();
        assert_eq!(Seen::from_bytes(bytes[0], &bytes[1..]), Some(seen));
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        let bytes = Seen { slot: 1, width: 4, height: 2, pixels: vec![0; 12] }.to_bytes();
        assert_eq!(Seen::from_bytes(2, &bytes[1..]), None);
        for wrong in [&bytes[1..8], &bytes[1..12], &bytes[1..16], &bytes[1..bytes.len() - 1], &[1; 40]] {
            assert_eq!(Seen::from_bytes(SEEN, wrong), None, "{} bytes", wrong.len());
        }
    }
}
