//! The picture of the output on the graphics card: decoded there, and offered to the encoder for the page.

use card_decode::{CardDecoder, Choice, Damage, Outcome};
pub use card_share::ShareName;
use card_share::{MIN_SLOTS, PixelFormat, ShareSpec};
use st_api::PROGRAM;
use st_final::Film;
use tracing::info;

/// What decodes the output and has it seen.
pub struct OnCard(CardDecoder);

impl OnCard {
    /// Whoever looks finds the picture under this name, in the size of the page.
    pub fn open(name: &ShareName) -> anyhow::Result<Self> {
        let (width, height) = PROGRAM;
        let spec = ShareSpec { width, height, format: PixelFormat::Yuv420, slots: MIN_SLOTS };
        let decoder = CardDecoder::open(c"streamer-final", &Choice::Best, name, &spec, None)?;
        info!("the output is decoded by {}", decoder.card());
        Ok(Self(decoder))
    }
}

impl Film for OnCard {
    fn decode(&mut self, data: &[u8], due: Option<i64>) -> anyhow::Result<Option<String>> {
        Ok(match self.0.decode(data, due)? {
            Outcome::Whole | Outcome::NoPicture => None,
            Outcome::Damaged(damage) => Some(words(damage)),
            Outcome::WaitsForKey => Some("the key picture before it is missing".into()),
        })
    }

    fn lookers(&self) -> usize {
        self.0.readers()
    }
}

/// What is wrong, for the log.
fn words(damage: Damage) -> String {
    match damage {
        Damage::Missing => "one before it is missing".into(),
        Damage::Broken => "its data is spoiled".into(),
        Damage::Inherited => "it is made from a damaged one".into(),
        Damage::Unreadable(why) => why,
    }
}
