//! The contract of streamer's API: the state and the commands. The ideas behind them are in `docs/API.md`.
//!
//! v1 only grows, and a client may be older or newer than streamer. So a value that an enum does not know is read as
//! `Unknown`, and a field added later needs `#[serde(default)]`.

mod command;
mod computer;
mod door;
mod inputs;
mod levels;
mod outputs;
mod settings;
mod state;
mod view;

pub use command::*;
pub use computer::*;
pub use door::*;
pub use inputs::*;
pub use levels::*;
pub use outputs::*;
pub use settings::*;
pub use state::*;
pub use view::*;

/// The version of the API. It only changes when an old client would break.
pub const API_VERSION: u32 = 1;
