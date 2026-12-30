//! The way of a recording to `streamer-out`, which writes the file. It gets the same packets that go out, and the engine
//! waits for nobody: what the other side does not take in time is left out up to the next key picture.

mod judge;
mod message;
mod offer;

pub use message::{Answer, Message, Room};
pub use offer::{Told, offer};
