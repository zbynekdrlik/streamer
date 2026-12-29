//! Makes the picture that is broadcast: the one of a source, or the fade between two of them, twice as wide and
//! twice as high.
//!
//! The sources come in 8 bits: the strih's program in 4:2:2 from vswitcher and in 4:2:0 from an OBS. The encoder
//! wants 4:2:0. All of it is BT.709 in the limited range, so nothing is converted to RGB between. A picture in 4:2:0
//! gets its missing rows of colour first. Then the fade is made in the size of the sources, and what comes out of
//! it is made larger with the Lanczos filter.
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
