//! A tone for each source, which swells so that a meter moves.

use std::f64::consts::TAU;

use st_api::{Signal, SourceId, State};
use st_beside::sound::Heard;

const RATE: i64 = 48_000;
/// Samples of a slot.
const SLOT: i64 = 1600;
/// It swells twice in five seconds.
const SWELLS: (i64, i64) = (2, 5 * RATE);

/// What there is to hear in this slot.
pub(crate) fn heard(state: &State, slot: i64) -> Heard {
    let sound = |source| {
        let is_there = state.sources.iter().any(|it| it.id == source && it.signal != Signal::Off);
        if is_there { tone(source, slot) } else { vec![[0.0; 2]; SLOT as usize] }
    };
    Heard { slot, program: sound(state.program), preview: sound(state.preview) }
}

/// It goes on from slot to slot. The right side is quieter, so that nobody takes one for the other.
fn tone(source: SourceId, slot: i64) -> Vec<[f32; 2]> {
    let (hertz, highest) = match source {
        SourceId::Pre => (220, 0.12),
        SourceId::Pro => (440, 0.4),
        SourceId::Post => (330, 0.2),
        SourceId::Test | SourceId::Unknown => (1000, 0.125),
    };
    let turn = |n: i64, (times, samples): (i64, i64)| {
        (TAU * (n * times).rem_euclid(samples) as f64 / samples as f64).sin()
    };
    let sample = |n| highest * (0.55 + 0.45 * turn(n, SWELLS)) * turn(n, (hertz, RATE));
    (slot * SLOT..(slot + 1) * SLOT).map(|n| [sample(n) as f32, 0.7 * sample(n) as f32]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_swells_twice_in_five_seconds_and_goes_on_from_slot_to_slot() {
        let highest = |slot, side: usize| {
            let samples = tone(SourceId::Test, slot);
            assert_eq!(samples.len(), 1600);
            samples.iter().map(|sample| sample[side]).fold(0.0, f32::max)
        };
        // The loudest and the quietest quarter of both swells.
        for (slot, left) in [(18, 0.125), (56, 0.0125), (93, 0.125), (131, 0.0125)] {
            assert!((highest(slot, 0) - left).abs() < 0.001, "slot {slot}: {}", highest(slot, 0));
            assert!((highest(slot, 1) - 0.7 * left).abs() < 0.001, "slot {slot}: {}", highest(slot, 1));
        }
        // A step from one sample to the next is never higher than within the tone.
        let (last, first) = (tone(SourceId::Test, 17)[1599][0], tone(SourceId::Test, 18)[0][0]);
        assert!((first - last).abs() < 0.02, "{last} {first}");
    }
}
