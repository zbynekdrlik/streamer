use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Settings;

/// The whole state of streamer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// The version of the API.
    pub api: u32,
    pub version: String,
    /// The name of the computer on the rig, for example `stream-snv`.
    #[serde(rename = "box")]
    pub box_name: String,
    /// The number of this state. Each change makes it one higher.
    pub rev: u64,
    /// When this state began, in ms since 1970.
    pub at_ms: u64,
    /// What goes out. During a fade it is the new source from the first picture on.
    pub program: SourceId,
    /// What goes out next. It is never the same as `program`.
    pub preview: SourceId,
    pub transition: Transition,
    /// How long a fade takes when the command does not say it. It is the one from the settings.
    pub fade_ms: u32,
    /// An older streamer does not say them.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub settings: Option<Settings>,
    pub sources: Vec<Source>,
    pub broadcast: Broadcast,
    pub recording: Recording,
    /// What is wrong now, for people, in Slovak.
    pub alerts: Vec<Alert>,
}

/// The pictures that streamer has, each with its sound. There are no others and nobody adds any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SourceId {
    /// Before the service.
    Pre,
    /// The program of the strih.
    Pro,
    /// After the service.
    Post,
    /// For tests of the rig, never for a service.
    Test,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl SourceId {
    pub const ALL: [Self; 4] = [Self::Pre, Self::Pro, Self::Post, Self::Test];

    /// The name for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pre => "PRE",
            Self::Pro => "PRO",
            Self::Post => "POST",
            Self::Test => "TEST",
            Self::Unknown => "?",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub signal: Signal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Signal {
    Ok,
    /// Pictures or sound come, but too late for their place.
    Late,
    /// There was a picture and it does not come any more. The last one stays.
    Lost,
    /// There has been none since the start.
    #[default]
    Off,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TransitionKind {
    Cut,
    Fade,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// The change of the program that runs now, or the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub active: bool,
    pub kind: TransitionKind,
    pub duration_ms: u32,
    /// What is fading away. Only while `active` is true.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub from: Option<SourceId>,
    /// When the fade began, in ms since 1970. Only while `active` is true.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub began_ms: Option<u64>,
}

/// What goes to restreamer. A wanted end is `on: false`; an outage is `on: true` with the state `retrying`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Broadcast {
    /// What was asked for last.
    pub on: bool,
    /// The client that asked for it. Missing before anybody has asked, and when streamer ended the broadcast of a test.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub by: Option<String>,
    /// When that was, in ms since 1970.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub since_ms: Option<u64>,
    pub state: OnAir,
    /// The address and the port of the restreamer that gets it, `127.0.0.1:1234` when it is on this computer.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub to: Option<String>,
}

/// How it stands with the connection to restreamer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OnAir {
    #[default]
    Off,
    /// It was asked for and has not been live yet.
    Connecting,
    Live,
    /// It was live and the connection is gone. streamer connects again by itself.
    Retrying,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    /// Whether it is to be recorded.
    pub on: bool,
    /// The client that asked for it. Missing when streamer did it by its own rule.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub by: Option<String>,
    /// When it was asked for, in ms since 1970. Only while it is on.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub since_ms: Option<u64>,
    /// When the recording ends by itself, in ms since 1970.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ends_at_ms: Option<u64>,
    pub state: Writing,
    /// The file that is being written. Only in the state `writing`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub file: Option<String>,
    /// How many whole hours of a recording the disk still takes, also while nothing is recorded. Missing while nobody
    /// knows it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fits_hours: Option<u32>,
    /// The whole path of the last file that is complete. It stays until the next one is, or until streamer starts anew.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub finished: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Writing {
    #[default]
    Off,
    /// It was asked for and nothing is in the file yet.
    Starting,
    Writing,
    /// It was asked for and cannot be written. streamer tries again by itself.
    Failed,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Alert {
    pub code: AlertCode,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub source: Option<SourceId>,
    /// For the operator, in Slovak.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertCode {
    /// A source that is on the air or in the preview has no picture.
    NoPicture,
    /// The sound of the strih does not come, or too late, while PRO is on the air or in the preview.
    NoSound,
    /// The computer has no time for pictures, and it was so already within the minute before.
    PicturesMissing,
    /// The broadcast is to run and restreamer does not take it.
    BroadcastDown,
    /// It is to be recorded and nothing is written.
    RecordingFailed,
    /// The disk takes only a few more hours of a recording.
    DiskLow,
    /// What was wanted before the start is not known. A person has to look what is on the air.
    Forgotten,
    /// What is wanted now does not get to the disk, and a restart would not go on with it.
    NotKept,
    /// The settings on the disk are damaged. The usual ones hold until somebody saves some.
    SettingsLost,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}
