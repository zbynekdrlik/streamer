//! The program of the strih over JPEG XS.

use std::collections::VecDeque;
use std::fmt::Display;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::ensure;
use grid_source::{Arrived, Counts, Ending, Grid, JpegXs, ReceiverConfig, Slot, Source, Traffic, Volume};
use st_api::{PictureInput, Quality, Resends, Signal, Way};

/// JPEG XS ends within 100 ms.
const PATIENCE: Duration = Duration::from_millis(1500);

const SLOT_MS: f64 = 1000.0 / 30.0;

/// Where the strih's program comes from, and how long it may take.
#[derive(Clone, Debug)]
pub struct Line {
    /// The computer that sends it, for example `strih-snv`.
    pub from: String,
    pub listen: SocketAddr,
    /// How long a picture waits for what is sent again, in ms.
    pub hold_ms: u32,
    /// How long after it was captured a picture goes out, in ms. More than the hold and a slot, because it is decoded
    /// after that, and at most a second.
    pub latency_ms: u32,
}

/// Receives it on a thread of its own.
pub struct Strih<P> {
    line: Line,
    source: Source<P>,
    grade: Grade,
}

impl<P: Clone + Send + 'static> Strih<P> {
    /// `keep` copies a picture to where it waits for its turn, or says why it cannot be used.
    pub fn start<E: Display + PartialEq + Send + 'static>(
        line: Line,
        grid: Grid,
        keep: impl FnMut(&Arrived) -> Result<P, E> + Send + 'static,
    ) -> anyhow::Result<Self> {
        check(&line)?;
        let ending = Arc::new(Ending::new(PATIENCE));
        let source = Source::start(&line.from, JpegXs::new(config(&line)), grid, keep, ending)?;
        Ok(Self { line, source, grade: Grade::default() })
    }

    /// The picture for a slot, or the last one again. To be asked once for each slot.
    pub fn picture(&mut self, slot: Slot) -> Option<P> {
        self.grade.slot(|| self.source.traffic().volume);
        self.source.take(slot)
    }

    pub fn signal(&self) -> Signal {
        match self.source.signal() {
            grid_source::Signal::Ok => Signal::Ok,
            grid_source::Signal::Late => Signal::Late,
            grid_source::Signal::Lost => Signal::Lost,
            grid_source::Signal::Off => Signal::Off,
        }
    }

    /// What has come until now.
    pub fn input(&self) -> PictureInput {
        let quality = self.grade.told();
        PictureInput {
            quality,
            ..counted(&self.line, self.signal(), self.source.counts(), self.source.traffic())
        }
    }
}

/// So many slots are a second.
const SECOND: u32 = 30;
/// So many pictures in a second say how large each of them was. One that is only half there makes it wrong by its part.
const ENOUGH: u64 = 20;
/// Pictures are counted when they are read, and their bytes when they come, so a busy second has too few pictures and
/// the next one too many. The middle one of so many seconds is right.
const MIDDLE_OF: usize = 5;
/// So many seconds a sender may need from the lowest quality to the highest.
const WAY_UP: usize = 60;
const HOUR: usize = 3600;

/// How well the pictures are, second by second. The names and the numbers are those of vswitcher.
#[derive(Debug, Default)]
struct Grade {
    slots: u32,
    before: Volume,
    lately: VecDeque<Option<u32>>,
    /// So many seconds something has come, without a longer pause.
    comes: usize,
    /// The seconds of the last hour, but for those on the way up.
    hour: VecDeque<Option<u32>>,
}

impl Grade {
    /// Looks once a second.
    fn slot(&mut self, volume: impl FnOnce() -> Option<Volume>) {
        self.slots += 1;
        if self.slots == SECOND {
            self.slots = 0;
            self.second(volume().unwrap_or_default());
        }
    }

    /// So much had come at the end of this second.
    fn second(&mut self, now: Volume) {
        let before = std::mem::replace(&mut self.before, now);
        let bytes = now.bytes.saturating_sub(before.bytes);
        let pictures = now.pictures.saturating_sub(before.pictures);
        let is_known = pictures >= ENOUGH && now.pixels > 0;
        let bits = is_known.then(|| (bytes as f64 * 8.0 / (pictures * now.pixels) as f64).round() as u32);
        self.lately.push_back(bits);
        self.lately.retain_back(MIDDLE_OF);
        let is_silent = self.lately.iter().all(Option::is_none);
        self.comes = if is_silent { 0 } else { self.comes + 1 };
        let bits = self.now().filter(|_| self.comes > WAY_UP);
        self.hour.push_back(bits);
        self.hour.retain_back(HOUR);
    }

    fn now(&self) -> Option<u32> {
        let mut known: Vec<_> = self.lately.iter().flatten().copied().collect();
        known.sort_unstable();
        (known.len() > MIDDLE_OF / 2).then(|| known[known.len() / 2])
    }

    fn told(&self) -> Option<Quality> {
        let bits_per_pixel = self.now()?;
        let lowest_in_hour = self.hour.iter().flatten().copied().fold(bits_per_pixel, u32::min);
        Some(Quality { bits_per_pixel, lowest_in_hour })
    }
}

/// How long after its first packet a picture with a part missing is given up, in ms.
fn given_up_ms(line: &Line) -> f64 {
    if line.hold_ms == 0 { 0.0 } else { f64::from(line.hold_ms) + SLOT_MS }
}

fn check(line: &Line) -> anyhow::Result<()> {
    let latency_ms = line.latency_ms;
    ensure!(f64::from(latency_ms) > given_up_ms(line), "a picture waits longer than its {latency_ms} ms");
    // `grid-source` takes an older one for one with a wrong clock.
    ensure!(latency_ms <= 1000, "{latency_ms} ms are more than a second");
    Ok(())
}

fn config(line: &Line) -> ReceiverConfig {
    ReceiverConfig {
        hold_ms: line.hold_ms,
        // A sender that hears of late pictures sends fewer bits. Here they are late only when their turn is over. The
        // receiver adds to it by itself how long it waits.
        late_ms: f64::from(line.latency_ms) - given_up_ms(line),
        ..ReceiverConfig::new(line.listen)
    }
}

/// `counts` are those of the grid, `traffic` those of the way.
fn counted(line: &Line, signal: Signal, counts: Counts, traffic: Traffic) -> PictureInput {
    let resends = |it: grid_source::Resends| Resends {
        resend_hold_ms: it.resend_hold_ms,
        asked: it.asked,
        asked_slices: it.asked_slices,
        recovered: it.recovered,
        too_late: it.too_late,
    };
    PictureInput {
        from: line.from.clone(),
        way: Way::JpegXs,
        signal,
        received: traffic.received,
        damaged: traffic.damaged,
        lost: traffic.lost,
        left_out: traffic.unsent,
        has_signal: traffic.has_signal,
        shown: counts.new,
        repeated: counts.repeated,
        dropped: counts.dropped + traffic.left_out,
        surplus: Some(counts.surplus),
        off_clock: counts.off_clock,
        latency_ms: Some(line.latency_ms),
        quality: None,
        resends: traffic.resends.map(resends),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn line() -> Line {
        Line { from: "strih-snv".into(), listen: ([127, 0, 0, 1], 1).into(), hold_ms: 800, latency_ms: 893 }
    }

    #[test]
    fn a_picture_is_late_when_its_turn_is_over() {
        let of = |hold_ms| config(&Line { hold_ms, ..line() });
        assert_eq!((of(800).listen, of(800).hold_ms), (line().listen, 800));
        // The receiver adds the hold and one slot to it by itself, when there is a hold.
        let ends = |hold_ms: u32| of(hold_ms).late_ms + f64::from(hold_ms) + 1000.0 / 30.0;
        assert!([800, 1].iter().all(|hold| (ends(*hold) - 893.0).abs() < 0.001));
        assert_eq!(of(0).late_ms, 893.0);
    }

    #[test]
    fn a_picture_has_to_be_whole_before_its_turn() {
        let is_right = |hold_ms, latency_ms| check(&Line { hold_ms, latency_ms, ..line() }).is_ok();
        assert!(is_right(800, 893) && is_right(70, 163), "those of the two houses");
        assert_eq!([833, 834].map(|latency| is_right(800, latency)), [false, true]);
        assert_eq!([1000, 1001].map(|latency| is_right(800, latency)), [true, false]);
        assert_eq!([0, 1].map(|latency| is_right(0, latency)), [false, true]);
    }

    const PIXELS: u64 = 1920 * 1080;

    /// What is told after each of these seconds: so many pictures came in it, and in so many bits a pixel.
    fn told(seconds: impl IntoIterator<Item = (u64, u64)>) -> Vec<Option<(u32, u32)>> {
        let (mut grade, mut all) = (Grade::default(), Volume { pixels: PIXELS, ..Volume::default() });
        let second = |(pictures, bits): (u64, u64)| {
            all.pictures += pictures;
            all.bytes += pictures * bits * PIXELS / 8;
            for _ in 0..30 {
                grade.slot(|| Some(all));
            }
            grade.told().map(|it| (it.bits_per_pixel, it.lowest_in_hour))
        };
        seconds.into_iter().map(second).collect()
    }

    #[test]
    fn the_quality_is_the_size_of_the_pictures() {
        assert_eq!(told([(30, 6); 4]), [None, None, Some((6, 6)), Some((6, 6))]);
        assert_eq!(told([(19, 6); 4]), [None; 4], "too few say nothing");
        assert_eq!(told([(20, 6); 3])[2], Some((6, 6)));
        // One busy second makes it no other one.
        assert_eq!(told([(30, 8), (30, 8), (30, 8), (30, 4), (30, 8)])[4], Some((8, 8)));
        assert_eq!(told([(30, 4), (30, 8), (30, 5), (30, 7), (30, 6)])[4], Some((6, 6)));
    }

    #[test]
    fn pictures_whose_size_nobody_knows_have_no_quality() {
        let mut grade = Grade::default();
        for second in 1..=5 {
            grade.second(Volume { pictures: 30 * second, bytes: 1000 * second, pixels: 0 });
        }
        assert_eq!(grade.told(), None);
    }

    #[test]
    fn the_quality_ends_with_the_pictures() {
        let gone = told([(30, 8); 5].into_iter().chain([(0, 0); 3]));
        assert_eq!(gone[5..], [Some((8, 8)), Some((8, 8)), None]);
    }

    #[test]
    fn the_lowest_quality_of_an_hour_is_known() {
        use std::iter::repeat_n;
        // A sender begins at the lowest one, and that is no fall.
        let begins = || repeat_n((30, 4), 50).chain(repeat_n((30, 8), 50));
        assert_eq!(told(begins()).last(), Some(&Some((8, 8))));
        // It has a minute for its way up.
        let lowest =
            |low| told(repeat_n((30, 4), low).chain(repeat_n((30, 8), 10))).last().copied().flatten();
        assert_eq!([lowest(58), lowest(59)], [Some((8, 8)), Some((8, 4))]);
        let falls = || begins().chain(repeat_n((30, 5), 5));
        assert_eq!(told(falls()).last(), Some(&Some((5, 5))));
        let after = |seconds| told(falls().chain(repeat_n((30, 8), seconds))).last().copied().flatten();
        assert_eq!([after(10), after(3600), after(3603)], [Some((8, 5)), Some((8, 5)), Some((8, 8))]);
    }

    #[test]
    fn each_count_has_its_name() {
        let counts = Counts { new: 1, repeated: 2, dropped: 30, surplus: 4, off_clock: 5 };
        let resends = grid_source::Resends {
            resend_hold_ms: 800,
            asked: 6,
            asked_slices: 7,
            recovered: 8,
            too_late: 9,
        };
        let traffic = Traffic {
            received: 10,
            damaged: Some(11),
            lost: Some(12),
            cut: 13,
            unsent: Some(14),
            has_signal: Some(true),
            left_out: 100,
            resends: Some(resends),
            volume: None,
        };
        let input = serde_json::to_value(counted(&line(), Signal::Late, counts, traffic)).unwrap();
        let expected = json!({
            "from": "strih-snv", "way": "jpeg-xs", "signal": "late",
            "received": 10, "damaged": 11, "lost": 12, "leftOut": 14, "hasSignal": true,
            "shown": 1, "repeated": 2, "dropped": 130, "surplus": 4, "offClock": 5, "latencyMs": 893,
            "resendHoldMs": 800, "asked": 6, "askedSlices": 7, "recovered": 8, "tooLate": 9,
        });
        assert_eq!(input, expected);
    }
}
