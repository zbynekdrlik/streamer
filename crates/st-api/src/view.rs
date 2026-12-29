//! How the live picture for a page is divided. All that streamer has is in one picture, so a page decodes only one and
//! everything in it is of the same moment.

use crate::SourceId;

/// The width and the height of all of it.
pub const VIEW: (u32, u32) = (1280, 1620);

/// Its bits a second, and the steps down for those whose line does not carry it.
pub const VIEW_RATES: (u32, [u32; 3]) = (10_000_000, [5_000_000, 3_000_000, 1_500_000]);

/// Where something is in the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Part {
    /// What goes out.
    pub const PROGRAM: Self = Self { left: 0, top: 0, width: 1280, height: 720 };
    /// What goes out next.
    pub const PREVIEW: Self = Self { left: 0, top: 720, width: 1280, height: 720 };

    /// The small one of a source. They stand side by side under both, in the order of [`SourceId::ALL`].
    pub fn of(source: SourceId) -> Option<Self> {
        let n = SourceId::ALL.iter().position(|it| *it == source)?;
        Some(Self { left: 320 * n as u32, top: 1440, width: 320, height: 180 })
    }
}
