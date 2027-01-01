use crate::tags::{MS, SAMPLES};
use crate::{Kind, Packet, Picture, Sound, Tag, h264};

/// Samples in a piece of the sound.
const PIECE: i64 = 1024;

/// Reads the tags of one connection, which [`Tags`](crate::Tags) have made. The next connection gets a new one of these.
///
/// The places are those in the connection: its first picture is 0.
#[derive(Default)]
pub struct Reader {
    /// What the decoder of the picture has to know.
    sets: Vec<u8>,
    /// Where the last piece of the sound ended.
    ended: Option<i64>,
}

impl Reader {
    /// None for what only says how the rest is to be decoded, and for what streamer does not send.
    pub fn read(&mut self, tag: &Tag) -> Option<Packet> {
        let at = i64::from(tag.ms) * MS;
        match (tag.kind, tag.body.as_slice()) {
            (Kind::Picture, [0x17, 0, _, _, _, record @ ..]) => {
                self.sets = h264::sets(record)?;
                None
            }
            (Kind::Picture, [kind @ (0x17 | 0x27), 1, _, _, _, units @ ..]) => {
                let (is_key, picture) = (*kind == 0x17, h264::with_codes(units));
                let data = if is_key { [&self.sets[..], &picture].concat() } else { picture };
                Some(Packet::Picture(Picture { slot: (at + SAMPLES / 2).div_euclid(SAMPLES), is_key, data }))
            }
            (Kind::Sound, [0xaf, 1, data @ ..]) => {
                // The times are whole ms. What is within that of the piece before goes on from there without a hole.
                let at = self.ended.filter(|ended| (at - ended).abs() <= MS).unwrap_or(at);
                self.ended = Some(at + PIECE);
                Some(Packet::Sound(Sound { at, data: data.into() }))
            }
            _ => None,
        }
    }
}
