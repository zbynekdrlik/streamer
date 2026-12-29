use astack_core::TruePeak;
use astack_loudness::LoudnessWindow;
use st_api::Level;

const RATE: u32 = 48_000;

/// Nothing is louder. A damaged sample would hold a meter at its top.
const MOST_DB: f64 = 40.0;

/// How loud one of the two sounds is.
pub(super) struct Meter {
    peaks: [TruePeak; 2],
    loudness: LoudnessWindow,
}

impl Default for Meter {
    fn default() -> Self {
        Self { peaks: [(); 2].map(|()| TruePeak::new(RATE)), loudness: LoudnessWindow::new(RATE) }
    }
}

impl Meter {
    /// The level after this piece of sound.
    pub fn hear(&mut self, frames: &[[f32; 2]]) -> Level {
        for [left, right] in frames {
            self.loudness.feed(&[*left], &[*right]);
        }
        let mut side = |n: usize| {
            // No number is no peak.
            let peak =
                frames.iter().map(|frame| self.peaks[n].next(f64::from(frame[n]), 0.0)).fold(0.0, f64::max);
            tenths((20.0 * peak.log10()).clamp(Level::BOTTOM_DB, MOST_DB))
        };
        Level { peak_db: [side(0), side(1)], lufs: self.loudness.short_term().map(tenths) }
    }
}

fn tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    /// A tone of 1 kHz, as high as this on each side.
    fn tone(seconds: usize, db: [f64; 2]) -> Vec<[f32; 2]> {
        let sample = |n: usize, db: f64| (10f64.powf(db / 20.0) * (TAU * n as f64 / 48.0).sin()) as f32;
        (0..seconds * RATE as usize).map(|n| db.map(|db| sample(n, db))).collect()
    }

    #[test]
    fn a_tone_is_as_loud_as_the_standard_says() {
        let mut meter = Meter::default();
        // Whole swings, so that the next piece goes on without a jump.
        let first = meter.hear(&tone(1, [-23.0; 2])[..34 * 48]);
        assert_eq!(first, Level { peak_db: [-23.0; 2], lufs: None }, "a loudness needs three seconds");
        let level = meter.hear(&tone(4, [-23.0; 2]));
        assert_eq!(level, Level { peak_db: [-23.0; 2], lufs: Some(-23.0) });
        assert_eq!(meter.hear(&tone(4, [-6.0, -20.0])).peak_db, [-6.0, -20.0]);
    }

    #[test]
    fn silence_and_broken_samples_are_shown_as_something() {
        let mut meter = Meter::default();
        let silent = Level { peak_db: [Level::BOTTOM_DB; 2], lufs: None };
        assert_eq!(meter.hear(&vec![[0.0; 2]; 4 * RATE as usize]), silent);
        assert_eq!(meter.hear(&[]), silent);
        let level = meter.hear(&[[f32::INFINITY, f32::NAN]; 100]);
        assert!(level.peak_db.iter().all(|db| (Level::BOTTOM_DB..=MOST_DB).contains(db)), "{level:?}");
        meter.hear(&vec![[0.0; 2]; RATE as usize]);
        assert_eq!(meter.hear(&tone(4, [-23.0; 2])).lufs, Some(-23.0), "it is over");
    }
}
