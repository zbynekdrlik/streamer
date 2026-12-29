//! What the engine and the simulator have in common around the rules of `st-core`: the time and the memory on the
//! disk. Nothing here waits, so it can live in the thread that makes the picture.

mod clock;
mod memory;

pub use clock::Clock;
pub use memory::{Memory, Remembered};
