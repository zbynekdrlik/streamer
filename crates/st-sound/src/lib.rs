//! The sound of what is broadcast: the fade between two sources, and AAC.
//!
//! Sound is counted in samples at 48 kHz. A picture and the [`PICTURE`] samples that belong to it have the same number
//! in the broadcast, so the two never have to be brought together later.

mod aac;
mod fade;

pub use aac::{Aac, Error, Packet};
pub use fade::fade;

/// Left and right, 1 is the loudest.
pub type Frame = [f32; 2];

/// Samples in a second.
pub const RATE: u32 = 48_000;

/// Samples for one picture, of which there are 30 in a second.
pub const PICTURE: usize = RATE as usize / 30;

/// The place of a sample says to which picture it belongs, also to those who count in their own numbers.
const _: () = assert!(PICTURE == 1600);
