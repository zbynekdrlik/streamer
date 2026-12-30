//! streamer without pictures: its real rules and its real server, and everything around them pretended, for making and
//! testing clients.

mod arrivals;
mod control;
mod departures;
mod owner;
mod tones;
mod world;

pub use arrivals::Missing;
pub use control::router as control;
pub use departures::Trouble;
pub use owner::{Simulator, start};
pub use world::{Pretended, World};
