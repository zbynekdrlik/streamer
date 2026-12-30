use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{SettingsArgs, SourceId, TransitionKind};

/// The longest fade streamer accepts.
pub const MAX_FADE_MS: u32 = 10_000;

/// Everything a client can ask streamer for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", content = "args", rename_all = "kebab-case")]
pub enum Command {
    /// Puts a source into the preview. One that is on the air already stays there and nothing changes.
    Preview(PreviewArgs),
    /// Puts the preview on the air; what was there goes into the preview. A cut during a fade ends the fade.
    Take(TakeArgs),
    /// Puts a source straight on the air; what was there goes into the preview.
    Program(ProgramArgs),
    /// Begins or ends the broadcast. An end that is asked for here is no outage.
    Broadcast(OnArgs),
    /// Begins or ends the recording by hand.
    Recording(OnArgs),
    /// Changes the settings that it names, and they hold at once.
    Settings(SettingsArgs),
    /// Loads the page that is PRE or POST anew. The old one is seen until the new one is there.
    Reload(ReloadArgs),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PreviewArgs {
    pub source: SourceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TakeArgs {
    pub kind: TransitionKind,
    /// The length of a fade; without it the one from the settings.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProgramArgs {
    pub source: SourceId,
    pub kind: TransitionKind,
    /// The length of a fade; without it the one from the settings.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReloadArgs {
    pub source: SourceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OnArgs {
    pub on: Switch,
}

/// `true`, `false`, or `"toggle"` for a simple button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Switch {
    Set(bool),
    Toggle(ToggleWord),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToggleWord {
    Toggle,
}

impl Switch {
    pub const TOGGLE: Self = Self::Toggle(ToggleWord::Toggle);

    /// The wanted value, given the present one.
    pub fn resolve(self, now: bool) -> bool {
        match self {
            Self::Set(on) => on,
            Self::Toggle(_) => !now,
        }
    }
}

/// Why streamer did not do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request cannot be read or has a wrong value.
    BadRequest,
    /// No source has this id.
    UnknownSource,
    /// The client is a tool, and this would touch PRO, or a broadcast or a recording that is no test.
    PeopleOnly,
    /// TEST never goes out while a service is broadcast. A tool hears `PeopleOnly` then.
    InService,
    /// A fade is running and another one cannot start. A cut can.
    TransitionActive,
    /// A web page from another machine may not use streamer from a browser.
    ForeignPage,
    /// Nothing is at this address.
    NotFound,
    /// This streamer does not have what the command needs. It is of no use to send it again.
    NotSupported,
    /// streamer does not answer.
    Unavailable,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// It was done, but something is not as it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Warning {
    /// The source is on the air now, but it has no picture.
    NoSignal,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}
