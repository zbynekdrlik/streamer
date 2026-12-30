//! The owner of the rules. The engine and the simulator both have one: it does what the server asks for, tells
//! everybody what changed, and keeps on the disk what is wanted.
//!
//! It never waits but at its end, so it can live in the thread that makes the picture.

mod clock;
mod desk;
mod memory;

pub use clock::Clock;
pub use desk::{Counts, Desk};
pub use memory::{Memory, Remembered};
