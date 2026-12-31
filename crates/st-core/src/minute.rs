use std::collections::VecDeque;
use std::time::Duration;

use st_api::Second;

/// So many pictures are a second.
const PICTURES: i64 = 30;
const SECONDS: usize = 60;

/// The last minute of the pictures, second by second. A second is known by the numbers of its pictures, so it needs no
/// clock.
#[derive(Clone, Debug, Default)]
pub struct Minute(VecDeque<Part>);

#[derive(Clone, Copy, Debug, Default)]
struct Part {
    number: i64,
    longest: Duration,
    left_out: u32,
    bytes: usize,
}

impl Minute {
    /// The picture with this number took so long and has so many bytes.
    pub fn made(&mut self, picture: i64, took: Duration, bytes: usize) {
        if let Some(part) = self.part(picture) {
            part.longest = part.longest.max(took);
            part.bytes += bytes;
        }
    }

    /// The place with this number has no picture.
    pub fn left_out(&mut self, picture: i64) {
        if let Some(part) = self.part(picture) {
            part.left_out += 1;
        }
    }

    /// None for one that is long over.
    fn part(&mut self, picture: i64) -> Option<&mut Part> {
        let number = picture.div_euclid(PICTURES);
        if self.0.back().is_none_or(|last| last.number < number) {
            self.0.push_back(Part { number, ..Part::default() });
            // One more, because the newest is not over.
            self.0.retain_back(SECONDS + 1);
        }
        self.0.iter_mut().rev().find(|part| part.number == number)
    }

    /// Those that are over, the newest one at the end.
    pub fn seconds(&self) -> Vec<Second> {
        let second = |part: &Part| Second {
            longest_ms: (part.longest.as_secs_f64() * 1000.0).round() as u32,
            left_out: part.left_out,
            kbit: (part.bytes / 125) as u32,
        };
        self.0.iter().rev().skip(1).rev().map(second).collect()
    }
}
