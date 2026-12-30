use std::ops::RangeInclusive;

use st_api::{Settings, SettingsArgs};

use crate::Refused;

/// Whether they can be used.
pub fn check(args: &SettingsArgs) -> Result<(), Refused> {
    within("fadeMs", args.fade_ms, Settings::FADE_MS)?;
    address("pre", args.pre.as_deref())?;
    address("post", args.post.as_deref())?;
    within("tailMs", args.tail_ms, Settings::TAIL_MS)?;
    within("keepFreeGb", args.keep_free_gb, Settings::KEEP_FREE_GB)?;
    within("soundMs", args.sound_ms, Settings::SOUND_MS)
}

fn within(field: &'static str, value: Option<u32>, all: RangeInclusive<u32>) -> Result<(), Refused> {
    match value {
        Some(value) if !all.contains(&value) => {
            Err(Refused::OutOf { field, value, least: *all.start(), most: *all.end() })
        }
        _ => Ok(()),
    }
}

/// An empty one is no page.
fn address(field: &'static str, address: Option<&str>) -> Result<(), Refused> {
    let Some(address) = address.filter(|it| !it.is_empty()) else { return Ok(()) };
    let rest = address.strip_prefix("http://").or_else(|| address.strip_prefix("https://"));
    let is_whole = rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '['));
    let is_one = !address.contains(|c: char| c.is_whitespace() || c.is_control());
    match is_whole && is_one && address.len() <= Settings::LONGEST_ADDRESS {
        true => Ok(()),
        false => Err(Refused::NoAddress(field)),
    }
}
