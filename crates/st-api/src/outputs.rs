use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Signal;

/// What goes out, counted. It is asked for apart from the state, as [`Inputs`](crate::Inputs) are. What nobody knows is
/// left out and never 0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Outputs {
    /// Since when all of it is counted, in ms since 1970. With another one the counts began at 0 again.
    pub since_ms: u64,
    pub pictures: PicturesMade,
    /// The last minute second by second, the newest one at the end. Shorter right after the start.
    #[serde(default)]
    pub seconds: Vec<Second>,
    /// In what all of it is encoded. The broadcast and the recording are the same bits.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub encoding: Option<Encoding>,
    pub broadcast: BroadcastSent,
    pub recording: RecordingWritten,
    /// The broadcast in the network. Missing while nobody says how it goes.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ndi: Option<NdiOutput>,
    /// The program's sound over Dante. Missing where it is not sent, and only the installation says that.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub dante: Option<DanteOutput>,
}

/// The pictures of the broadcast, 30 for a second, also while nothing is broadcast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PicturesMade {
    pub made: u64,
    /// Those of them that were made after their time, because something had held up the computer. Nobody sees that.
    pub late: u64,
    /// The places without a picture, because there was no time for it. There the last one stayed.
    pub left_out: u64,
    /// When the last of these places was, in ms since 1970.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub left_out_at_ms: Option<u64>,
    /// How long it takes until a picture is drawn and encoded, in ms, the mean of the last second. For the next one there
    /// is time after 33 ms.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub takes_ms: Option<u32>,
}

/// The pictures of one second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Second {
    /// How long it took until the slowest of them was drawn and encoded, in ms.
    pub longest_ms: u32,
    /// The places without a picture.
    pub left_out: u32,
    /// How many kbit they have, without the sound.
    pub kbit: u32,
}

/// What is asked of the encoders. What comes of it is in [`Second`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Encoding {
    pub picture: PictureEncoding,
    pub sound: SoundEncoding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PictureEncoding {
    /// Such as `H.264 High`.
    pub codec: String,
    /// The graphics card that does it, by its name.
    pub by: String,
    pub width: u32,
    pub height: u32,
    pub per_second: u32,
    /// At most so many kbit a second. A still picture needs less.
    pub kbit: u32,
    /// A key picture, with which a viewer can begin, comes at least so often, in ms.
    pub key_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SoundEncoding {
    /// Such as `AAC-LC`.
    pub codec: String,
    /// So many kbit a second.
    pub kbit: u32,
    /// Samples a second.
    pub hz: u32,
    pub channels: u32,
}

/// What restreamer got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastSent {
    pub width: u32,
    pub height: u32,
    /// Of all broadcasts together. Two answers say how many bits a second go out.
    pub bytes: u64,
    /// The pictures that it did not get, because the way to it was too slow.
    pub left_out: u64,
    /// How often the connection to it was lost while something was broadcast.
    #[serde(default)]
    pub outages: u32,
    /// How much of the broadcast waits to be sent, in ms. Near 0 as long as the way is fast enough. When it is 2000,
    /// there is no room for the next pictures.
    #[serde(default)]
    pub waits_ms: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordingWritten {
    /// The size of the file that is written now. It is known a moment after the file has begun.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub bytes: Option<u64>,
    /// What is free on the disk of the recordings, also what has to stay free.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub free_bytes: Option<u64>,
    /// The pictures that are missing in the recordings, because the disk was too slow.
    pub left_out: u64,
}

/// The broadcast as a source of NDI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NdiOutput {
    /// Its name in the network, such as `STREAM-SNV (stream)`.
    pub name: String,
    /// `ok` while it can be taken, and `lost` while it cannot, or is only black.
    pub signal: Signal,
    /// How many take it now.
    pub receivers: u32,
    /// Why it is not `ok`, in English.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

/// The program's sound over Dante, for the computer that mixes it. What a viewer hears comes back to it there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DanteOutput {
    /// Its two channels in the network, left and right, such as `PGM L`.
    pub channels: [String; 2],
    /// `ok` while it can be taken, and `lost` while the Dante device does not run.
    pub signal: Signal,
    /// Whether somebody takes it now.
    pub is_taken: bool,
    /// Samples, 48,000 for a second, that went out as silence because the sound was not there in time.
    pub silent: u64,
}
