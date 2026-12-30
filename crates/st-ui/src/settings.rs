//! What can be set under "Nastavenia": how each value is shown, and how what somebody typed is understood.

use std::ops::RangeInclusive;

use st_api::{Settings, SettingsArgs, Signal, SourceId, State};

use crate::control::signal;

/// Each of them saves itself as soon as somebody leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Pre,
    Post,
    /// How long a fade takes.
    Fade,
    /// How long the recording goes on after POST.
    Tail,
    /// How much of the disk stays free.
    Free,
    /// How long the sound waits for the picture.
    Sound,
}

/// So many of what is kept are one of what is shown.
const S: u32 = 1000;

impl Field {
    /// What is allowed, how much of it is one of what is shown, and what that is called. A page has an address instead.
    fn number(self) -> Option<(RangeInclusive<u32>, u32, &'static str)> {
        match self {
            Self::Pre | Self::Post => None,
            Self::Fade => Some((Settings::FADE_MS, S, "s")),
            Self::Tail => Some((Settings::TAIL_MS, S, "s")),
            Self::Free => Some((Settings::KEEP_FREE_GB, 1, "GB")),
            Self::Sound => Some((Settings::SOUND_MS, 1, "ms")),
        }
    }

    pub fn unit(self) -> &'static str {
        self.number().map_or("", |(_, _, unit)| unit)
    }

    /// What is in the field while nobody types there.
    pub fn shown(self, settings: &Settings) -> String {
        match self {
            Self::Pre => settings.pre.clone(),
            Self::Post => settings.post.clone(),
            // So it is seen that it can be a part of a second.
            Self::Fade if settings.fade_ms.is_multiple_of(S) => format!("{},0", settings.fade_ms / S),
            Self::Fade => number(settings.fade_ms, S),
            Self::Tail => number(settings.tail_ms, S),
            Self::Free => number(settings.keep_free_gb, 1),
            Self::Sound => number(settings.sound_ms, 1),
        }
    }

    /// What somebody typed, or why it cannot be so.
    pub fn read(self, typed: &str) -> Result<SettingsArgs, String> {
        let typed = typed.trim();
        Ok(match self {
            Self::Pre => SettingsArgs { pre: Some(address(typed)?), ..SettingsArgs::default() },
            Self::Post => SettingsArgs { post: Some(address(typed)?), ..SettingsArgs::default() },
            Self::Fade => SettingsArgs { fade_ms: self.value(typed)?, ..SettingsArgs::default() },
            Self::Tail => SettingsArgs { tail_ms: self.value(typed)?, ..SettingsArgs::default() },
            Self::Free => SettingsArgs { keep_free_gb: self.value(typed)?, ..SettingsArgs::default() },
            Self::Sound => SettingsArgs { sound_ms: self.value(typed)?, ..SettingsArgs::default() },
        })
    }

    fn value(self, typed: &str) -> Result<Option<u32>, String> {
        let Some((all, per, unit)) = self.number() else { return Ok(None) };
        let value = typed.replace(',', ".").parse::<f64>().map(|it| (it * f64::from(per)).round());
        match value {
            Ok(it) if it >= f64::from(*all.start()) && it <= f64::from(*all.end()) => Ok(Some(it as u32)),
            _ => {
                let [least, most] = [all.start(), all.end()].map(|it| number(*it, per));
                Err(format!("Zadaj číslo od {least} do {most} {unit}."))
            }
        }
    }
}

/// Such as `2`, or `0,25`.
fn number(value: u32, per: u32) -> String {
    (f64::from(value) / f64::from(per)).to_string().replace('.', ",")
}

/// People leave out how it begins, and Stav does not say it either.
fn address(typed: &str) -> Result<String, String> {
    // Whoever wrote it with a mistake did not leave it out.
    let first = typed.split([':', '/']).next().unwrap_or_default().to_lowercase();
    let begins = typed.contains("://") || ["http", "https"].contains(&&first[..]);
    let whole = if typed.is_empty() || begins { typed.into() } else { format!("http://{typed}") };
    match whole.is_empty() || Settings::is_address(&whole) {
        true => Ok(whole),
        false => Err("Adresa stránky sa začína http:// alebo https:// a nemá v sebe medzery.".into()),
    }
}

/// An address as people read it.
pub fn short(address: &str) -> &str {
    address.split_once("://").map_or(address, |(_, rest)| rest)
}

/// Why there is no picture of a page.
pub fn trouble(state: &State, source: SourceId) -> Option<&'static str> {
    let settings = state.settings.as_ref()?;
    let address = if source == SourceId::Pre { &settings.pre } else { &settings.post };
    match signal(state, source) {
        _ if address.is_empty() => Some("bez adresy je obraz čierny"),
        Signal::Lost | Signal::Off => Some("neprichádza"),
        Signal::Ok | Signal::Late | Signal::Unknown => None,
    }
}
