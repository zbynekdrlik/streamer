//! The live pictures for a page. What goes out is one of its own, because it comes back from restreamer. The preview and
//! the sources are in another one together, so they are of the same moment, and this says how it is divided.

use crate::SourceId;

/// The width and the height of what goes out.
pub const PROGRAM: (u32, u32) = (1920, 1080);

/// Its bits a second, and the steps down for those whose line does not carry it.
pub const PROGRAM_RATES: (u32, [u32; 3]) = (16_000_000, [8_000_000, 4_000_000, 2_000_000]);

/// The width and the height of the other one.
pub const VIEW: (u32, u32) = (1280, 900);

/// The same for it.
pub const VIEW_RATES: (u32, [u32; 3]) = (7_000_000, [4_000_000, 2_000_000, 1_000_000]);

/// Where something is in the one with the preview and the sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Part {
    /// What goes out next.
    pub const PREVIEW: Self = Self { left: 0, top: 0, width: 1280, height: 720 };

    /// The small one of a source. They stand side by side under the preview, in the order of [`SourceId::ALL`].
    pub fn of(source: SourceId) -> Option<Self> {
        let n = SourceId::ALL.iter().position(|it| *it == source)?;
        Some(Self { left: 320 * n as u32, top: 720, width: 320, height: 180 })
    }
}
