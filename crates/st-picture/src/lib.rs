//! Makes the picture that is broadcast: the one of a source, or the fade between two of them, twice as wide and
//! twice as high.
//!
//! The sources come in 8 bits and 4:2:2, the encoder wants 4:2:0. Both are BT.709 in the limited range, so
//! nothing is converted to RGB between. The fade is made in the size of the sources, and what comes out of it is
//! made larger with the filter in [`lanczos`].
//!
//! Everything is counted in whole numbers. [`cpu`] says what the right picture is, to the byte.

pub mod cpu;
mod lanczos;
mod picture;
mod share;

pub use picture::{Error, Picture, Program, Size};
pub use share::Share;

/// What the picture is made of.
#[derive(Debug, Clone, Copy)]
pub struct Plan<'a> {
    pub first: Picture<'a>,
    /// What it fades to, and how much of that is seen.
    pub fade: Option<(Picture<'a>, Share)>,
}
