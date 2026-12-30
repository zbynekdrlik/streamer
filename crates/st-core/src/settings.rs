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
    match address {
        Some(address) if !address.is_empty() && !Settings::is_address(address) => {
            Err(Refused::NoAddress(field))
        }
        _ => Ok(()),
    }
}
