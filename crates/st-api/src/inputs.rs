use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Signal;

/// What arrives from outside, counted. It is asked for apart from the state, because it changes all the time. The
/// words are those of vswitcher's cameras and its sound. What nobody knows is left out and never 0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Inputs {
    /// Since when all of it is counted, in ms since 1970. With another one the counts began at 0 again.
    pub since_ms: u64,
    /// The program of the strih.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub picture: Option<PictureInput>,
    /// Its sound.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub sound: Option<SoundInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PictureInput {
    /// The computer that sends it, for example `strih-snv`.
    pub from: String,
    pub way: Way,
    pub signal: Signal,
    /// The pictures that came and were read.
    pub received: u64,
    /// Those of them that came with a part missing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub damaged: Option<u64>,
    /// The pictures that never came or could not be read. They are counted when the next one comes. After more than ten
    /// seconds without a picture only those are lost that the sender says it has sent.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lost: Option<u64>,
    /// Those of the lost ones that the sender left out itself, so that nothing happened to them on the way.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub left_out: Option<u64>,
    /// Whether the sender has a picture itself. Without one it sends black.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub has_signal: Option<bool>,
    /// The places on the grid with a new picture.
    pub shown: u64,
    /// The places without one, so that the last picture stayed.
    pub repeated: u64,
    /// The pictures that came and were never shown: too late, or another one took their place.
    pub dropped: u64,
    /// Those of them that are no fault, because the sender sends more than there are places.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub surplus: Option<u64>,
    /// The pictures whose time was far from the computer's clock.
    pub off_clock: u64,
    /// How old a picture is when it is shown, in ms.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub latency_ms: Option<u32>,
    /// Missing while no picture comes, and in the first seconds.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub quality: Option<Quality>,
    #[serde(flatten)]
    pub resends: Option<Resends>,
}

/// How well a picture over JPEG XS is. Its sender goes down as soon as a picture is lost or late, and up again by one after
/// ten good seconds or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Quality {
    /// From 4 to 8.
    pub bits_per_pixel: u32,
    /// The lowest of the last hour. A sender begins at 4, and its way up from there in the first minute does not count.
    pub lowest_in_hour: u32,
}

impl Quality {
    /// The best that a sender gives.
    pub const HIGHEST: u32 = 8;
}

/// The parts of the pictures that did not come, and the sender was asked for them again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Resends {
    /// How long a picture waits for what is missing, in ms. With 0 nothing is asked for again.
    pub resend_hold_ms: u32,
    /// The packets that were asked for again.
    pub asked: u64,
    /// The slices of a picture of which nothing came, so that nobody knows how many packets they were.
    pub asked_slices: u64,
    /// The packets that came after they were asked for, and in time.
    pub recovered: u64,
    /// The slices that were not whole in time although they were asked for.
    pub too_late: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SoundInput {
    pub signal: Signal,
    /// How much later than it comes the sound belongs to the picture, in ms.
    pub delay_ms: u32,
    /// The packets that came.
    pub packets: u64,
    /// The samples, 48,000 for a second, that never came. From the first sound on also all the time in which nothing
    /// comes.
    pub lost: u64,
    /// The breaks between the packets, and how often the Dante device began anew.
    pub gaps: u64,
    /// How often the sound was not there when it had to be heard, or did not go on where it ended.
    pub underruns: u64,
}

/// How the pictures come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    JpegXs,
    /// Something a newer streamer knows and this version of the types does not.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}
