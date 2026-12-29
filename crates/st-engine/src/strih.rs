//! The program of the strih over JPEG XS.

use std::fmt::Display;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::ensure;
use grid_source::{Arrived, Counts, Ending, Grid, JpegXs, ReceiverConfig, Slot, Source, Traffic};
use st_api::{PictureInput, Resends, Signal, Way};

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
        Ok(Self { line, source })
    }

    /// The picture for a slot, or the last one again.
    pub fn picture(&self, slot: Slot) -> Option<P> {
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
        counted(&self.line, self.signal(), self.source.counts(), self.source.traffic())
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
