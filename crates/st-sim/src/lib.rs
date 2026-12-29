//! streamer without pictures: its real rules and its real server, and everything around them pretended, for making and
//! testing clients.

mod control;
mod owner;
mod world;

pub use control::router as control;
pub use owner::{Simulator, start};
pub use world::{Pretended, World};
