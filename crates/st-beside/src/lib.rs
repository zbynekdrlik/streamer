//! The ways between the engine and the programs beside it: `streamer-out` writes a recording ([`reel`]), `streamer-pages`
//! draws PRE and POST ([`pages`]), `streamer-server` lets people see and hear what goes out ([`sound`]), `streamer-ndi`
//! sends it over the network (the same and [`sight`]) and says how that goes ([`ndi`]), and `streamer-final` decodes the
//! output again ([`written`]) and gives it to the server ([`mod@back`]). Each is a process of its own, so that a fault in it
//! does not end the broadcast.
//!
//! All of them are always installed together, so what they say over their unix sockets has no version.

pub mod back;
mod life;
mod live;
pub mod ndi;
pub mod pages;
pub mod reel;
pub mod sight;
pub mod sound;
mod wire;
pub mod written;

pub use life::Life;
pub use live::{Live, serve};
pub use wire::{Said, connected, hear, say};
