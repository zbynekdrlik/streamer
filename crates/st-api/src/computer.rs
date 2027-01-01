use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How the computer is, and the programs of streamer on it. Nobody looks at it while nobody asks. What nobody knows is
/// left out and never 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub processor: Load,
    /// The graphics card.
    pub card: Load,
    /// How much of its memory is taken, by all programs together.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub memory_percent: Option<u32>,
    /// Whether its clock goes with the one that all of the rig go by.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub clock_locked: Option<bool>,
    /// Empty when nobody knows how they run.
    pub programs: Vec<Program>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Load {
    /// How busy it is.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub percent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub celsius: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: ProgramId,
    pub state: Runs,
    /// Since when it runs, in ms since 1970.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub since_ms: Option<u64>,
    /// How many times it ended by itself and was started again, since somebody started streamer.
    pub restarts: u32,
}

/// The programs that streamer is made of. A fault in one does not end the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProgramId {
    /// Makes the picture and the sound, and sends the broadcast.
    Engine,
    /// Writes the recording.
    Out,
    /// Sends the broadcast over NDI.
    Ndi,
    /// Draws PRE and POST.
    Pages,
    /// Makes the live picture for the page.
    View,
    /// Takes the output back and shows it on the page.
    Final,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl ProgramId {
    pub const ALL: [Self; 6] = [Self::Engine, Self::Out, Self::Ndi, Self::Pages, Self::View, Self::Final];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Runs {
    Runs,
    Starts,
    /// It ended by itself, and is started again.
    Fails,
    /// Nobody has started it, or it is not installed.
    Off,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}
