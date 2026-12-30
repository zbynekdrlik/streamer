use serde::{Deserialize, Serialize};

use crate::ErrorCode;

/// What holds until somebody changes it, over every start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// How long a fade takes when the command does not say it.
    pub fade_ms: u32,
}

/// What the server asks the owner of the state for, beside the state and the commands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// The answer is [`Settings`].
    Settings,
    /// The answer is [`Inputs`](crate::Inputs).
    Inputs,
    /// The answer is [`Outputs`](crate::Outputs), without what the engine does not know itself.
    Outputs,
    /// `was` is what the client has read, and `client` how it calls itself. The answer is [`Changed`].
    Change { was: Settings, new: Settings, client: Option<String> },
}

/// How a change of the settings ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Changed {
    Done,
    /// Somebody else was faster.
    Stale,
    Refused {
        code: ErrorCode,
        message: String,
    },
}
