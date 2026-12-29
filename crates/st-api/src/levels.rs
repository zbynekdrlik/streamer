use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How loud it is, for a meter: about thirty times a second over `/api/v1/levels`. Both are missing while nobody knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Levels {
    /// What goes out.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub program: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub preview: Option<Level>,
}

/// In tenths, as people read it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    /// The highest peak of the left and of the right since the last message, in dBTP. Never under [`Level::BOTTOM_DB`].
    pub peak_db: [f64; 2],
    /// The loudness of the last three seconds, in LUFS. Silence has none.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lufs: Option<f64>,
}

impl Level {
    /// Nobody hears what is quieter.
    pub const BOTTOM_DB: f64 = -60.0;
}
