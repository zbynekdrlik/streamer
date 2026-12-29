//! The engine: it makes the broadcast, slot by slot, out of what the sources have and what is wanted.
//!
//! Pictures, sound and time are given to it ([`Sources`], [`Engine::beat`]), so the same ones always make the same
//! broadcast.

mod engine;
mod shown;
mod strih;

pub use engine::{Engine, Maker, Sources};
pub use shown::{Fade, Shown};
pub use strih::{Line, Strih};
