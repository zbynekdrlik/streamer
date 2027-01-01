//! What really goes out, decoded again as a viewer gets it: PGM on streamer's page.
//!
//! An [`Output`] has the two ways on which it comes, what the engine's encoders write and what restreamer gives back, and
//! knows which of them counts. On each of them ([`Line`]) picture and sound wait for their time and are then shown, whole
//! or not: what is missing then is seen and heard as missing. None of it has a clock, whoever turns it says which slot it
//! is. A [`Player`] gives them what came ([`News`]), and a [`Screen`] has the picture decoded and seen.

mod diary;
mod ear;
mod line;
mod news;
mod output;
mod player;
mod screen;
mod track;

pub use line::{DELAY, GONE, Line, Next};
pub use news::{News, of_engine, of_restreamer};
pub use output::{Output, PATIENCE, Turn};
pub use player::Player;
pub use screen::{Film, Screen, WAITING};
