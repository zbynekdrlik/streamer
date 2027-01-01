//! The way of the broadcast to restreamer.
//!
//! What is encoded goes into a [`Queue`], which never makes the encoder wait. [`Tags`] makes of it what goes over one
//! RTMP connection: picture and sound count their time from the same picture on, and that one is a key picture.
//! [`broadcast`] keeps such a connection, and [`Restreamer`] makes it.
//!
//! [`Playing`] is the same broadcast back, for whoever shows what really goes out, and [`Reader`] makes packets of it again.

mod back;
mod broadcast;
mod h264;
mod queue;
mod restreamer;
mod tags;

pub use back::Reader;
pub use broadcast::{Connection, Target, broadcast};
pub use queue::Queue;
pub use restreamer::{Playing, Publishing, Restreamer, Trouble};
pub use tags::{Kind, Tag, Tags};

/// Something encoded, with its place in the broadcast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    Picture(Picture),
    Sound(Sound),
}

impl Packet {
    /// So many bytes are encoded in it.
    fn length(&self) -> u64 {
        match self {
            Self::Picture(Picture { data, .. }) | Self::Sound(Sound { data, .. }) => data.len() as u64,
        }
    }
}

/// One picture of the stream in H.264.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its number in the broadcast, 30 for a second. It goes on evenly, also when the clock of the rig is set.
    pub slot: i64,
    /// Whether a decoder can begin with it. Then its data has the parameter sets too.
    pub is_key: bool,
    /// With start codes (Annex B).
    pub data: Vec<u8>,
}

/// A piece of the sound in AAC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// The place of its first sample, 48,000 for a second and 1600 for a picture. The picture 0 begins at 0.
    pub at: i64,
    /// Without a header.
    pub data: Vec<u8>,
}
