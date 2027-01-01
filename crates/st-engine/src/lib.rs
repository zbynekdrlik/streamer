//! The engine: it makes the broadcast, slot by slot, out of what the sources have and what is wanted.
//!
//! Pictures, sound and time are given to it ([`Sources`], [`Engine::beat`]), so the same ones always make the same
//! broadcast.

mod card;
mod dante;
mod engine;
mod first;
mod keeper;
mod live;
mod marker;
mod packets;
mod pages;
mod shown;
mod sight;
mod strih;
mod takes;

pub use card::OnCard;
pub use dante::{Channel, Dante, Timing, device};
pub use engine::{CATCHES_UP, Engine, KEY_MS, Maker, Out, Pictures, Sources, Way, keeps_free, wants};
pub use first::first_runtime;
pub use keeper::Keeper;
pub use live::Live;
pub use marker::{Need, Twin};
pub use packets::Packets;
pub use pages::Pages;
pub use shown::{Fade, Shown};
pub use sight::{Kept, Painter};
pub use strih::{Line, Strih};
