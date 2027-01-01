//! What the encoders wrote, as it is sent and recorded: `streamer-final` shows it while nothing is broadcast.

use std::sync::Arc;

use st_send::{Packet, Picture, Sound};
use tokio::sync::broadcast;

use crate::wire::{heard_maybe, maybe};
use crate::{Live, Said};

/// So many pieces may wait for whoever takes them: some two seconds.
const WAIT: usize = 150;

/// A piece of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// None while no broadcast is wanted.
    pub run: Option<Run>,
    pub packet: Packet,
}

/// The broadcast that is wanted now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub number: u64,
    /// Where it goes, with the name that it has there, which is nobody else's business.
    pub to: Arc<str>,
}

/// A server with a longer address is none.
const LONGEST: usize = 1024;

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
        let (number, to) = match &self.run {
            Some(Run { number, to }) => (Some(*number), to.as_bytes()),
            None => (None, &[][..]),
        };
        let length = (to.len() as u32).to_be_bytes();
        [&[kind], &place.to_be_bytes()[..], &maybe(number), &length, to, data].concat()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let (place, rest) = rest.split_first_chunk()?;
        let (place, (number, rest)) = (i64::from_be_bytes(*place), heard_maybe(rest)?);
        let (length, rest) = rest.split_first_chunk()?;
        let length = Some(u32::from_be_bytes(*length) as usize).filter(|it| *it <= LONGEST)?;
        let (to, data) = rest.split_at_checked(length)?;
        let (to, data) = (str::from_utf8(to).ok()?.into(), data.to_vec());
        let run = number.map(|number| Run { number, to });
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
            let run = |number, to: &str| Some(Run { number, to: to.into() });
            for run in [None, run(0, ""), run(u64::MAX, "rtmp://127.0.0.1:1234/live/ž")] {
                let written = Written { run, packet: packet.clone() };
                let bytes = written.to_bytes();
                assert_eq!(Written::from_bytes(bytes[0], &bytes[1..]), Some(written));
            }
        }
    }

    #[test]
    fn what_is_no_piece_is_refused() {
        let said = |to: &str| {
            let run = Some(Run { number: 1, to: to.into() });
            Written { run, packet: Packet::Sound(Sound { at: 1, data: vec![] }) }.to_bytes()
        };
        let whole = said("ab");
        for length in 1..whole.len() {
            assert_eq!(Written::from_bytes(SOUND, &whole[1..length]), None, "{length} bytes");
        }
        assert_eq!(Written::from_bytes(4, &whole[1..]), None);
        assert_eq!(Written::from_bytes(SOUND, &[&whole[1..whole.len() - 1], &[0xff]].concat()), None);
        let is_taken = |length: usize| Written::from_bytes(SOUND, &said(&"a".repeat(length))[1..]).is_some();
        assert_eq!([1024, 1025].map(is_taken), [true, false]);
    }
}
