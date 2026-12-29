//! The picture of the broadcast on the graphics card: what `st_picture::cpu` draws, to the byte.
//!
//! A [`Shelf`] has the memory in which the pictures of the sources wait for their turn; the thread of a source copies
//! them there. A [`Drawer`] makes the program out of one or two of them, in images from which the encoder takes it.
//! An [`Encoder`] does this and encodes it on the same card.

mod drawer;
mod encoder;
mod offer;
mod pager;
mod shelf;

pub use card_compute;
pub use card_share;
pub use drawer::{Drawer, Shown};
pub use encoder::{Both, Broken, Encoded, Encoder};
pub use offer::{NoPage, Offer};
pub use pager::Pager;
pub use shelf::{Full, Held, Shelf};
