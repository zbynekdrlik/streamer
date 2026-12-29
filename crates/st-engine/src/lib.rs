//! The engine: it makes the broadcast, slot by slot, out of what the sources have and what is wanted.
//!
//! Pictures, sound and time are given to it ([`Sources`], [`Engine::beat`]), so the same ones always make the same
//! broadcast.

mod card;
mod dante;
mod engine;
mod live;
mod pages;
mod shown;
mod strih;

pub use card::OnCard;
pub use dante::{Dante, Timing};
pub use engine::{Engine, Maker, Out, Pictures, Sources, Way, hours};
pub use live::Live;
pub use pages::Pages;
pub use shown::{Fade, Shown};
pub use strih::{Line, Strih};
