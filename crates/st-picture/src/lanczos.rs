//! The filter that makes a line twice as long: Lanczos of six points, the one that the stream's OBS uses.
//!
//! **The brightness.** The middle of a new sample lies a quarter of an old one before or after the old one's
//! middle, across and down.
//!
//! **The colour.** Across, a sample of colour stands at the first of its two pixels, before and after. So a new one
//! lies an eighth before an old one or three eighths after it. Down, nothing is done: the 4:2:2 picture has as many
//! rows of colour as the 4:2:0 picture of twice the height, and each stands between the same two new rows.

/// What the weights of one new sample are together.
pub(crate) const WHOLE: i32 = 1 << 11;

/// The weights for the new samples with an even and with an odd number.
pub(crate) type Weights = [[i32; 6]; 2];

pub(crate) const BRIGHT: Weights = [[15, -139, 555, 1828, -273, 62], [62, -273, 1828, 555, -139, 15]];
pub(crate) const COLOURED: Weights = [[4, -63, 247, 1992, -174, 42], [62, -303, 1573, 901, -217, 32]];

/// The largest number that comes up: both directions of the brightness one after the other, and the rounding.
const LARGEST: i64 = {
    let mut sum = 0;
    let mut n = 0;
    while n < 6 {
        sum += BRIGHT[0][n].unsigned_abs() as i64;
        n += 1;
    }
    255 * sum * sum + (WHOLE as i64 * WHOLE as i64) / 2
};
const _: () = assert!(LARGEST <= i32::MAX as i64, "32 bits are enough");

/// The old samples that a new one is made of, with their weights. `length` is the length of the old line. Beyond
/// its ends the first and the last sample go on.
pub(crate) fn around(at: usize, length: usize, weights: &Weights) -> [(usize, i32); 6] {
    let odd = at % 2;
    let place = |n: usize| (at / 2 + odd + n).saturating_sub(3).min(length - 1);
    std::array::from_fn(|n| (place(n), weights[odd][n]))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    fn lanczos(x: f64) -> f64 {
        let x = x * PI;
        3.0 * x.sin() * (x / 3.0).sin() / (x * x)
    }

    /// The weights for a new sample at `place`, counted in old ones from the one with the number 3.
    fn exact(place: f64, first: usize) -> [f64; 6] {
        let weights: [f64; 6] = std::array::from_fn(|n| lanczos((first + n) as f64 - 3.0 - place));
        let sum: f64 = weights.iter().sum();
        weights.map(|weight| weight / sum * f64::from(WHOLE))
    }

    #[test]
    fn the_weights_are_those_of_the_filter() {
        for (weights, places) in [(BRIGHT, [-0.25, 0.25]), (COLOURED, [-0.125, 0.375])] {
            for (odd, place) in places.into_iter().enumerate() {
                let exact = exact(place, odd);
                for (weight, exact) in weights[odd].into_iter().zip(exact) {
                    assert!((f64::from(weight) - exact).abs() <= 0.5, "{place}: {weight} and {exact}");
                }
                assert_eq!(weights[odd].iter().sum::<i32>(), WHOLE, "{place}");
            }
        }
    }

    #[test]
    fn a_new_sample_is_made_of_the_six_around_it() {
        let places = |at| around(at, 100, &BRIGHT).map(|(place, _)| place);
        assert_eq!(places(20), [7, 8, 9, 10, 11, 12]);
        assert_eq!(places(21), [8, 9, 10, 11, 12, 13]);
        assert_eq!(around(20, 100, &BRIGHT).map(|(_, weight)| weight), BRIGHT[0]);
        assert_eq!(around(21, 100, &BRIGHT).map(|(_, weight)| weight), BRIGHT[1]);
    }

    #[test]
    fn a_line_goes_on_beyond_its_ends() {
        let places = |at, length| around(at, length, &BRIGHT).map(|(place, _)| place);
        assert_eq!(places(0, 8), [0, 0, 0, 0, 1, 2]);
        assert_eq!(places(3, 8), [0, 0, 1, 2, 3, 4]);
        assert_eq!(places(15, 8), [5, 6, 7, 7, 7, 7]);
        assert_eq!(places(1, 1), [0; 6]);
    }
}
