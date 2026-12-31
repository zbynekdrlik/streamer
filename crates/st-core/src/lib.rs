//! The rules of streamer: what a command changes, what follows from it, and who may ask for it.
//!
//! Commands, news and the time go in, the state comes out. There is no clock here, no thread and no disk, so the
//! same calls always give the same state. The rules in words are in `docs/API.md`.

mod broadcast;
mod gaps;
mod minute;
mod recording;
mod refused;
mod settings;
mod streamer;
mod switch;
mod time;

pub use broadcast::WantedBroadcast;
pub use minute::Minute;
pub use recording::WantedRecording;
pub use refused::Refused;
pub use settings::check;
pub use streamer::{Done, News, Setup, Streamer, Wanted};
pub use time::Now;
