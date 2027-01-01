use std::collections::VecDeque;
use std::mem::take;

use crate::{Packet, Picture, Sound, h264};

/// Samples for one picture, and in a millisecond.
pub(crate) const SAMPLES: i64 = 1600;
pub(crate) const MS: i64 = 48;

/// So much sound waits for the first picture: a little more than there is in the two seconds between two key pictures.
/// What is older can only be from before it.
const WAITING: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
}

/// The body of an FLV tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub kind: Kind,
    /// Since the first picture of the connection.
    pub ms: u32,
    pub body: Vec<u8>,
}

/// Makes what goes over one connection. The next connection gets a new one of these.
///
/// It begins with a key picture, and its time is 0 for both. Before it come what the decoders have to know, and after
/// it the sound from the same time on.
pub struct Tags {
    /// What the decoder of the sound has to know.
    config: Vec<u8>,
    /// Sound that came before the first picture.
    waits: VecDeque<Sound>,
    began: Option<Began>,
}

struct Began {
    slot: i64,
    /// What the decoder of the picture knows.
    record: Vec<u8>,
}

impl Tags {
    /// `config` is what the encoder of the sound says of itself (AudioSpecificConfig).
    pub fn new(config: &[u8]) -> Self {
        Self { config: config.into(), waits: VecDeque::new(), began: None }
    }

    /// What is to be sent now, in this order.
    pub fn of(&mut self, packet: &Packet) -> Vec<Tag> {
        match packet {
            Packet::Picture(picture) => self.picture(picture),
            Packet::Sound(sound) => self.sound(sound),
        }
    }

    fn picture(&mut self, picture: &Picture) -> Vec<Tag> {
        let record = if picture.is_key { h264::record(&picture.data) } else { None };
        let is_first = self.began.is_none();
        let mut tags = Vec::new();
        if let Some(record) =
            record.filter(|new| self.began.as_ref().is_none_or(|began| began.record != *new))
        {
            let slot = self.began.as_ref().map_or(picture.slot, |began| began.slot);
            tags.push(Tag {
                kind: Kind::Picture,
                ms: ms((picture.slot - slot) * SAMPLES),
                body: video(true, 0, &record),
            });
            self.began = Some(Began { slot, record });
        }
        let Some(began) = &self.began else { return tags };
        if is_first {
            tags.push(Tag { kind: Kind::Sound, ms: 0, body: audio(0, &self.config) });
        }
        let body = video(picture.is_key, 1, &h264::with_lengths(&picture.data));
        tags.push(Tag { kind: Kind::Picture, ms: ms((picture.slot - began.slot) * SAMPLES), body });
        for sound in take(&mut self.waits) {
            tags.extend(self.sound(&sound));
        }
        tags
    }

    fn sound(&mut self, sound: &Sound) -> Vec<Tag> {
        let Some(began) = &self.began else {
            if self.waits.len() == WAITING {
                self.waits.pop_front();
            }
            self.waits.push_back(sound.clone());
            return Vec::new();
        };
        // Up to the first picture nobody would see what it belongs to.
        let samples = sound.at - began.slot * SAMPLES;
        if samples < 0 {
            return Vec::new();
        }
        vec![Tag { kind: Kind::Sound, ms: ms(samples), body: audio(1, &sound.data) }]
    }
}

/// So many samples in ms, to the nearest one. RTMP begins at 0 again after 49 days.
fn ms(samples: i64) -> u32 {
    ((samples + MS / 2) / MS) as u32
}

/// `what` is 0 for what a decoder has to know, and 1 for a picture. All pictures are shown in the order in which they
/// come, so the three bytes that could say something else are 0.
fn video(is_key: bool, what: u8, data: &[u8]) -> Vec<u8> {
    let kind = if is_key { 0x17 } else { 0x27 };
    [&[kind, what, 0, 0, 0], data].concat()
}

fn audio(what: u8, data: &[u8]) -> Vec<u8> {
    [&[0xaf, what], data].concat()
}
