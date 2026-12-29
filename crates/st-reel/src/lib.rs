//! The way of a recording from the engine to `streamer-out`, which writes the file.
//!
//! Both are always installed together, so the [`Message`]s on the unix socket between them have no version. The engine
//! gives the same packets that go out ([`offer`]), and waits for nobody: what the other side does not take in time is
//! left out up to the next key picture.

mod message;
mod offer;

pub use message::{Answer, Message, hear, say};
pub use offer::offer;
