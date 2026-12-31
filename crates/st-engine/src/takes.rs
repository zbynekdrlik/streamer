//! How long it takes until a picture is drawn and encoded, and how large it is.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use st_api::Second;
use st_core::Minute;

/// So many pictures are a second.
const SECOND: usize = 30;

#[derive(Default)]
pub struct Takes {
    /// The numbers of those that are not done, and when each was begun.
    begun: VecDeque<(i64, Instant)>,
    /// The last ones that are done.
    took: VecDeque<Duration>,
    /// The number of the last one that was begun.
    last: Option<i64>,
    minute: Minute,
}

impl Takes {
    /// The numbers go up by one from slot to slot. One that is never begun is a slot without a picture.
    pub fn begins(&mut self, number: i64, now: Instant) {
        if let Some(last) = self.last.replace(number) {
            (last + 1..number).for_each(|left_out| self.minute.left_out(left_out));
        }
        self.begun.push_back((number, now));
    }

    /// They are done in the order in which they were begun.
    pub fn is_done(&mut self, number: i64, now: Instant, bytes: usize) {
        while let Some((begun, since)) = self.begun.pop_front_if(|(begun, _)| *begun <= number) {
            if begun == number {
                let took = now.duration_since(since);
                self.minute.made(number, took, bytes);
                self.took.push_back(took);
                self.took.retain_back(SECOND);
            }
        }
    }

    /// Of the last second. None before the first one is done.
    pub fn mean(&self) -> Option<Duration> {
        let all: Duration = self.took.iter().sum();
        all.checked_div(self.took.len() as u32)
    }

    /// The last minute.
    pub fn seconds(&self) -> Vec<Second> {
        self.minute.seconds()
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
            takes.is_done(n, slot(n) + 40 * MS, 1);
            assert_eq!(takes.mean(), Some(40 * MS));
        }
        for n in 10..40 {
            takes.begins(n, slot(n));
            takes.is_done(n, slot(n) + if n % 2 == 0 { 10 * MS } else { 20 * MS }, 1);
        }
        assert_eq!(takes.mean(), Some(15 * MS), "the first ones are over");
    }

    #[test]
    fn several_can_be_under_way() {
        let (mut takes, start) = (Takes::default(), Instant::now());
        for n in 1..=3 {
            takes.begins(n, start + n as u32 * MS);
        }
        takes.is_done(1, start + 11 * MS, 1);
        assert_eq!(takes.mean(), Some(10 * MS));
        // The second one never came out.
        takes.is_done(3, start + 23 * MS, 1);
        assert_eq!(takes.mean(), Some(15 * MS));
        takes.is_done(2, start + 90 * MS, 1);
        assert_eq!(takes.mean(), Some(15 * MS), "nobody waits for it any more");
    }

    #[test]
    fn a_number_that_is_never_begun_is_a_place_without_a_picture() {
        let (mut takes, start) = (Takes::default(), Instant::now());
        for n in (60..120).filter(|n| ![70, 71, 95].contains(n)) {
            takes.begins(n, start);
            takes.is_done(n, start + n as u32 * MS, 1000);
        }
        let second = |longest_ms, left_out, kbit| Second { longest_ms, left_out, kbit };
        assert_eq!(takes.seconds(), [second(89, 2, 28 * 8)], "the other one is not over");
        takes.begins(120, start);
        takes.is_done(120, start, 1000);
        assert_eq!(takes.seconds(), [second(89, 2, 28 * 8), second(119, 1, 29 * 8)]);
    }
}
