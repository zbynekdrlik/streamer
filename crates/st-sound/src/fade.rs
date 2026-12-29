use crate::Frame;

/// The sound of one picture of a fade, of which `passed` pictures out of `all` are over. The first source goes and the
/// second comes in a straight line, as in OBS, and the line goes on from one picture to the next. A fade that is over
/// has only the second one.
pub fn fade(first: &[Frame], second: &[Frame], passed: u64, all: u64) -> Vec<Frame> {
    if passed >= all {
        return second.to_vec();
    }
    let samples = first.len() as f64;
    let both = first.iter().zip(second).enumerate();
    both.map(|(n, (first, second))| {
        let share = ((passed as f64 + n as f64 / samples) / all as f64) as f32;
        std::array::from_fn(|side| first[side] * (1.0 - share) + second[side] * share)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: [Frame; 4] = [[1.0, 0.5]; 4];
    const SECOND: [Frame; 4] = [[0.0, -0.5]; 4];

    #[test]
    fn it_goes_in_a_straight_line_over_all_pictures() {
        let line: Vec<_> = (0..3).flat_map(|passed| fade(&FIRST, &SECOND, passed, 2)).collect();
        let left: Vec<_> = line.iter().map(|frame| frame[0]).collect();
        assert_eq!(left, [1.0, 0.875, 0.75, 0.625, 0.5, 0.375, 0.25, 0.125, 0.0, 0.0, 0.0, 0.0]);
        let right: Vec<_> = line.iter().map(|frame| frame[1]).collect();
        assert_eq!(right, [0.5, 0.375, 0.25, 0.125, 0.0, -0.125, -0.25, -0.375, -0.5, -0.5, -0.5, -0.5]);
    }

    #[test]
    fn a_fade_without_pictures_is_over() {
        assert_eq!(fade(&FIRST, &SECOND, 0, 0), SECOND);
    }
}
