use std::ops::RangeInclusive;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ErrorCode, MAX_FADE_MS};

/// What holds until somebody changes it, over every start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// How long a fade takes when the command does not say it.
    pub fade_ms: u32,
    /// The address of the page that is PRE. It is empty when there is none.
    pub pre: String,
    /// The address of the page that is POST. It is empty when there is none.
    pub post: String,
    /// So long after POST came on the air, or after the broadcast ended, the recording ends.
    pub tail_ms: u32,
    /// So many GB of the disk stay free of recordings.
    pub keep_free_gb: u32,
    /// How long after it was heard the sound of the strih goes out. The picture has a delay of its own.
    pub sound_ms: u32,
}

/// What a computer has that says nothing else.
impl Default for Settings {
    fn default() -> Self {
        let sound_ms = *Self::SOUND_MS.start();
        let (pre, post) = Default::default();
        Self { fade_ms: 2000, pre, post, tail_ms: 30_000, keep_free_gb: 5, sound_ms }
    }
}

impl Settings {
    pub const FADE_MS: RangeInclusive<u32> = 0..=MAX_FADE_MS;
    pub const TAIL_MS: RangeInclusive<u32> = 0..=600_000;
    /// A disk that is full holds up more than the recording.
    pub const KEEP_FREE_GB: RangeInclusive<u32> = 1..=10_000;
    /// All of the sound of a picture has to be there, and it is kept for ten seconds.
    pub const SOUND_MS: RangeInclusive<u32> = 65..=9000;
    /// How many letters an address has at most.
    pub const LONGEST_ADDRESS: usize = 2000;

    /// Whether a page can be there.
    pub fn is_address(text: &str) -> bool {
        let rest = text.strip_prefix("http://").or_else(|| text.strip_prefix("https://"));
        let is_whole = rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '['));
        let is_one = !text.contains(|c: char| c.is_whitespace() || c.is_control());
        is_whole && is_one && text.chars().count() <= Self::LONGEST_ADDRESS
    }

    /// These with some of them changed.
    pub fn with(self, args: &SettingsArgs) -> Self {
        let text = |new: &Option<String>, now| new.clone().unwrap_or(now);
        Self {
            fade_ms: args.fade_ms.unwrap_or(self.fade_ms),
            pre: text(&args.pre, self.pre),
            post: text(&args.post, self.post),
            tail_ms: args.tail_ms.unwrap_or(self.tail_ms),
            keep_free_gb: args.keep_free_gb.unwrap_or(self.keep_free_gb),
            sound_ms: args.sound_ms.unwrap_or(self.sound_ms),
        }
    }

    /// Those that are other ones than there.
    pub fn unlike(&self, there: &Self) -> SettingsArgs {
        fn other<T: Clone + PartialEq>(mine: &T, theirs: &T) -> Option<T> {
            (mine != theirs).then(|| mine.clone())
        }
        SettingsArgs {
            fade_ms: other(&self.fade_ms, &there.fade_ms),
            pre: other(&self.pre, &there.pre),
            post: other(&self.post, &there.post),
            tail_ms: other(&self.tail_ms, &there.tail_ms),
            keep_free_gb: other(&self.keep_free_gb, &there.keep_free_gb),
            sound_ms: other(&self.sound_ms, &there.sound_ms),
        }
    }
}

/// Some of the [`Settings`]. The others stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsArgs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tail_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_free_gb: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_ms: Option<u32>,
}

/// All of them.
impl From<Settings> for SettingsArgs {
    fn from(all: Settings) -> Self {
        Self {
            fade_ms: Some(all.fade_ms),
            pre: Some(all.pre),
            post: Some(all.post),
            tail_ms: Some(all.tail_ms),
            keep_free_gb: Some(all.keep_free_gb),
            sound_ms: Some(all.sound_ms),
        }
    }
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
    /// Whether people work through the client with this name. The answer is a `bool`.
    IsPerson { client: String },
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Another value for each.
    fn other() -> Settings {
        Settings {
            fade_ms: 1,
            pre: "http://a/".into(),
            post: "http://b/".into(),
            tail_ms: 2,
            keep_free_gb: 3,
            sound_ms: 400,
        }
    }

    #[test]
    fn what_is_not_named_stays() {
        let (usual, other) = (Settings::default(), other());
        assert_eq!(usual.clone().with(&SettingsArgs::default()), usual);
        assert_eq!(usual.clone().with(&other.clone().into()), other);
        let one = SettingsArgs { post: Some(String::new()), ..SettingsArgs::default() };
        assert_eq!(other.clone().with(&one), Settings { post: String::new(), ..other });
    }

    #[test]
    fn only_what_is_another_one_is_named() {
        let (usual, other) = (Settings::default(), other());
        assert_eq!(usual.unlike(&usual), SettingsArgs::default());
        assert_eq!(other.unlike(&usual), other.clone().into());
        let tail = Settings { tail_ms: 7, ..usual.clone() };
        assert_eq!(tail.unlike(&usual), SettingsArgs { tail_ms: Some(7), ..SettingsArgs::default() });
        assert_eq!(serde_json::to_string(&tail.unlike(&usual)).unwrap(), r#"{"tailMs":7}"#);
    }

    #[test]
    fn an_address_says_how_the_page_is_got() {
        let long = |more: usize| format!("http://{}", "ž".repeat(Settings::LONGEST_ADDRESS - 7 + more));
        for right in ["http://a", "https://a.b/c?d=e#f", "http://[::1]:80/", "http://žiar/", &long(0)] {
            assert!(Settings::is_address(right), "{right}");
        }
        for wrong in ["", "a", "http://", "http:///a", "ftp://a", "http://a b", "http://a\n", &long(1)] {
            assert!(!Settings::is_address(wrong), "{wrong}");
        }
    }

    /// As one kept it that knew only the fade.
    #[test]
    fn the_file_of_an_older_one_is_understood() {
        let kept: SettingsArgs = serde_json::from_str(r#"{"fadeMs": 700, "newer": 1}"#).unwrap();
        assert_eq!(kept, SettingsArgs { fade_ms: Some(700), ..SettingsArgs::default() });
    }
}
