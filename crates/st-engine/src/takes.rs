//! How long it takes until a picture is drawn and encoded.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// So many pictures are a second.
const SECOND: usize = 30;

#[derive(Default)]
pub struct Takes {
    /// The numbers of those that are not done, and when each was begun.
    begun: VecDeque<(i64, Instant)>,
    /// The last ones that are done.
    took: VecDeque<Duration>,
}

impl Takes {
    pub fn begins(&mut self, number: i64, now: Instant) {
        self.begun.push_back((number, now));
    }

    /// They are done in the order in which they were begun.
    pub fn is_done(&mut self, number: i64, now: Instant) {
        while let Some((begun, since)) = self.begun.pop_front_if(|(begun, _)| *begun <= number) {
            if begun == number {
                self.took.push_back(now.duration_since(since));
                self.took.retain_back(SECOND);
            }
        }
    }

    /// Of the last second. None before the first one is done.
    pub fn mean(&self) -> Option<Duration> {
        let all: Duration = self.took.iter().sum();
        all.checked_div(self.took.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn it_is_the_mean_of_the_last_second() {
        let (mut takes, start) = (Takes::default(), Instant::now());
        let slot = |n: i64| start + 33 * n as u32 * MS;
        assert_eq!(takes.mean(), None);
        for n in 0..10 {
            takes.begins(n, slot(n));
            takes.is_done(n, slot(n) + 40 * MS);
            assert_eq!(takes.mean(), Some(40 * MS));
        }
        for n in 10..40 {
            takes.begins(n, slot(n));
            takes.is_done(n, slot(n) + if n % 2 == 0 { 10 * MS } else { 20 * MS });
        }
        assert_eq!(takes.mean(), Some(15 * MS), "the first ones are over");
    }

    #[test]
    fn several_can_be_under_way() {
        let (mut takes, start) = (Takes::default(), Instant::now());
        for n in 1..=3 {
            takes.begins(n, start + n as u32 * MS);
        }
        takes.is_done(1, start + 11 * MS);
        assert_eq!(takes.mean(), Some(10 * MS));
        // The second one never came out.
        takes.is_done(3, start + 23 * MS);
        assert_eq!(takes.mean(), Some(15 * MS));
        takes.is_done(2, start + 90 * MS);
        assert_eq!(takes.mean(), Some(15 * MS), "nobody waits for it any more");
    }
}
