//! A tone for each source, which swells so that a meter moves.

use std::f64::consts::TAU;

use st_api::{Signal, SourceId, State};
use st_beside::sound::Heard;

const RATE: i64 = 48_000;
/// Samples of a slot.
const SLOT: i64 = 1600;
/// How many times it swells in five seconds.
const SWELLS: i64 = 2;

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
    let turn = |n: i64, times: i64, seconds: i64| {
        let period = RATE * seconds;
        (TAU * (n * times).rem_euclid(period) as f64 / period as f64).sin()
    };
    let sample = |n| highest * (0.55 + 0.45 * turn(n, SWELLS, 5)) * turn(n, hertz, 1);
    (slot * SLOT..(slot + 1) * SLOT).map(|n| [sample(n) as f32, 0.7 * sample(n) as f32]).collect()
}
