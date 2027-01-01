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
    /// The output as it comes back. Missing while nobody says how it goes.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub back: Option<OutputBack>,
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

/// The output as the viewers get it: streamer takes the broadcast back from restreamer, and decodes and plays it. While
/// nothing is broadcast, it is what the encoders write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutputBack {
    /// Since when it is counted, in ms since 1970. With another one the counts began at 0 again.
    pub since_ms: u64,
    /// Missing while nothing of it comes.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub from: Option<BackFrom>,
    /// Those that came. The next three are faults that a viewer sees.
    pub pictures: u64,
    /// Those that never came. They are counted when the next one comes, or the first one of the next connection. Until a
    /// broadcast or a connection has given its first one, each slot has lost its picture.
    pub missing: u64,
    /// Those that came after their time.
    pub late: u64,
    /// Those that could not be decoded whole. They are decoded only while somebody looks at them.
    pub damaged: u64,
    /// How long there was no sound where there should have been some.
    pub silent_ms: u64,
    /// For so many the computer had no time to look. PGM stood then, and nobody knows of a fault of the broadcast.
    pub unseen: u64,
    /// When the last of them was, in ms since 1970. Missing without one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub unseen_at_ms: Option<u64>,
    /// When the last fault was, in ms since 1970. Missing without one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fault_at_ms: Option<u64>,
}

impl OutputBack {
    /// It grows with each fault.
    pub fn faults(&self) -> u64 {
        self.missing + self.late + self.damaged + self.silent_ms
    }
}

/// From where the output comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BackFrom {
    /// It is the broadcast, as restreamer took it in.
    Restreamer,
    /// Nothing is broadcast. It is what the encoders write, the same that a broadcast would be.
    Engine,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_fault_of_the_output_counts() {
        let back = OutputBack {
            since_ms: 100,
            from: None,
            pictures: 200,
            missing: 1,
            late: 2,
            damaged: 4,
            silent_ms: 8,
            unseen: 400,
            unseen_at_ms: None,
            fault_at_ms: None,
        };
        assert_eq!(back.faults(), 15);
    }
}
