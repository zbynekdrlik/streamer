//! What the encoders wrote, as it is sent and recorded: `streamer-final` shows it while nothing is broadcast.

use st_send::{Packet, Picture, Sound};
use tokio::sync::broadcast;

use crate::wire::{heard_maybe, maybe};
use crate::{Live, Said};

/// So many pieces may wait for whoever takes them: some two seconds.
const WAIT: usize = 150;

/// A piece of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The number of the broadcast that is wanted now, or none.
    pub run: Option<u64>,
    pub packet: Packet,
}

const PICTURE: u8 = 1;
const KEY_PICTURE: u8 = 2;
const SOUND: u8 = 3;

impl Said for Written {
    fn to_bytes(&self) -> Vec<u8> {
        let (kind, place, data) = match &self.packet {
            Packet::Picture(Picture { slot, is_key: false, data }) => (PICTURE, slot, data),
            Packet::Picture(Picture { slot, is_key: true, data }) => (KEY_PICTURE, slot, data),
            Packet::Sound(Sound { at, data }) => (SOUND, at, data),
        };
        [&[kind], &place.to_be_bytes()[..], &maybe(self.run), data].concat()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let (place, rest) = rest.split_first_chunk()?;
        let (place, (run, data)) = (i64::from_be_bytes(*place), heard_maybe(rest)?);
        let data = data.to_vec();
        let packet = match kind {
            PICTURE | KEY_PICTURE => {
                Packet::Picture(Picture { slot: place, is_key: kind == KEY_PICTURE, data })
            }
            SOUND => Packet::Sound(Sound { at: place, data }),
            _ => return None,
        };
        Some(Self { run, packet })
    }
}

/// Where the engine puts it.
pub type Writings = Live<Written>;

/// For `streamer-final`.
pub fn writings() -> Writings {
    broadcast::channel(WAIT).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_heard_as_it_was_said() {
        let picture = |slot, is_key| Packet::Picture(Picture { slot, is_key, data: vec![0, 0, 1, 0x65] });
        let sound = |data| Packet::Sound(Sound { at: -1024, data });
        for packet in [picture(53_956_800_000, true), picture(-1, false), sound(vec![7; 300]), sound(vec![])]
        {
            for run in [None, Some(0), Some(u64::MAX)] {
                let written = Written { run, packet: packet.clone() };
                let bytes = written.to_bytes();
                assert_eq!(Written::from_bytes(bytes[0], &bytes[1..]), Some(written));
            }
        }
    }

    #[test]
    fn what_is_no_piece_is_refused() {
        let whole = Written { run: Some(1), packet: Packet::Sound(Sound { at: 1, data: vec![] }) }.to_bytes();
        for length in 1..whole.len() {
            assert_eq!(Written::from_bytes(SOUND, &whole[1..length]), None, "{length} bytes");
        }
        assert_eq!(Written::from_bytes(4, &whole[1..]), None);
    }
}
