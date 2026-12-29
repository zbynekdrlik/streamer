//! How far a fade is.

/// How much of the second picture is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share(u32);

impl Share {
    const WHOLE: u32 = 1 << 16;

    /// `part` out of `whole`, for example the pictures of a fade that have passed out of all of them. More than
    /// the whole is the whole, and so is anything out of nothing: a fade without pictures is over.
    pub fn of(part: u64, whole: u64) -> Self {
        if part >= whole {
            return Self(Self::WHOLE);
        }
        let share = u128::from(part) * u128::from(Self::WHOLE) / u128::from(whole);
        Self(share as u32)
    }

    /// Out of 65,536.
    pub fn part(self) -> u32 {
        self.0
    }

    /// Both samples together, the second one with its share.
    pub(crate) fn mix(self, first: u8, second: u8) -> u8 {
        let sum = u32::from(first) * (Self::WHOLE - self.0) + u32::from(second) * self.0;
        ((sum + Self::WHOLE / 2) / Self::WHOLE) as u8
    }

    /// The same with nine times the samples, rounded once.
    pub(crate) fn mix_ninefold(self, first: u32, second: u32) -> u8 {
        let sum = first * (Self::WHOLE - self.0) + second * self.0;
        ((sum + 9 * Self::WHOLE / 2) / (9 * Self::WHOLE)) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_goes_from_nothing_to_the_whole() {
        let after = |part| Share::of(part, 60).mix(16, 235);
        assert_eq!([0, 15, 30, 45, 60, 61].map(after), [16, 71, 126, 180, 235, 235]);
        assert_eq!(Share::of(0, 0).mix(16, 235), 235, "a fade without pictures is over");
        assert_eq!(Share::of(u64::MAX - 1, u64::MAX).mix(0, 255), 255);
    }

    #[test]
    fn what_is_the_same_in_both_stays() {
        for value in 0..=255 {
            for part in 0..=60 {
                assert_eq!(Share::of(part, 60).mix(value, value), value);
            }
        }
    }
}
