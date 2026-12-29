//! The sound of the strih over Dante.

use std::sync::Arc;

use dlink::tape::{Counts, Tape, Taped};
use dlink::{Config, HostError, Place};
use grid_source::Slot;
use st_api::{Signal, SoundInput};
use st_sound::{Frame, PICTURE};

/// Places of the tape in a ms.
const MS: i64 = 48;

/// Receives it on threads of its own, by its time.
pub struct Dante {
    taped: Taped,
    pub(crate) tape: Arc<Tape>,
    timing: Timing,
}

/// When the sound goes out. In ms after it was heard, and for the picture after it was captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub picture_ms: u32,
    pub sound_ms: i32,
}

impl Timing {
    /// The place of the first sample that goes out with the picture of this slot.
    pub(crate) fn begin(self, slot: Slot) -> u64 {
        // The slots and the places are both counted from 1970.
        let picture = slot.0 as i64 * PICTURE as i64;
        let later = (i64::from(self.picture_ms) - i64::from(self.sound_ms)) * MS;
        u64::try_from(picture + later).unwrap_or(0)
    }
}

impl Dante {
    /// The device `config` says, with two channels that it hears. It waits for its network by itself.
    pub fn start(config: Config, place: Place, timing: Timing) -> Result<Self, HostError> {
        let tape = Arc::<Tape>::default();
        let taped = Taped::start(config, place, Arc::clone(&tape))?;
        Ok(Self { taped, tape, timing })
    }

    /// The sound for the picture of a slot, silence where nothing came.
    pub fn sound(&self, slot: Slot) -> [Frame; PICTURE] {
        cut(&self.tape, self.timing.begin(slot))
    }

    /// What has come until now.
    pub fn input(&self) -> SoundInput {
        counted(self.timing, self.taped.comes(), self.taped.counts())
    }
}

fn cut(tape: &Tape, begin: u64) -> [Frame; PICTURE] {
    let mut sound = [[0.0; 2]; PICTURE];
    sound.copy_from_slice(&tape.read(begin, PICTURE));
    sound
}

fn counted(timing: Timing, comes: bool, counts: Counts) -> SoundInput {
    let signal = match (comes, counts.packets) {
        (true, _) => Signal::Ok,
        (false, 0) => Signal::Off,
        (false, _) => Signal::Lost,
    };
    SoundInput {
        signal,
        delay_ms: timing.sound_ms,
        packets: counts.packets,
        lost: counts.lost,
        gaps: counts.gaps,
        underruns: counts.jumps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMING: Timing = Timing { picture_ms: 893, sound_ms: 147 };

    /// The picture is seen 893 ms after it was captured. What is heard then came 147 ms before that.
    #[test]
    fn the_sound_is_the_one_that_goes_out_with_the_picture() {
        let slot = Slot(53_956_800_000);
        let second = 53_956_800_000 / 30;
        assert_eq!(TIMING.begin(slot), second * 48_000 + (893 - 147) * 48);
        assert_eq!(TIMING.begin(Slot(slot.0 + 1)), TIMING.begin(slot) + 1600);
        let later = Timing { picture_ms: 100, sound_ms: 364 };
        assert_eq!(later.begin(slot), second * 48_000 - 264 * 48);
        assert_eq!(later.begin(Slot(0)), 0, "there is nothing before 1970");
    }

    #[test]
    fn what_did_not_come_is_silent() {
        let tape = Tape::default();
        let frames: Vec<Frame> = (0..2000).map(|n| [n as f32 / 2000.0, -0.5]).collect();
        tape.write(1_000_000, &frames);
        let whole = cut(&tape, 1_000_100);
        assert_eq!((whole[0], whole[1599]), (frames[100], frames[1699]));
        let end = cut(&tape, 1_001_000);
        assert_eq!((end[999], end[1000], end[1599]), (frames[1999], [0.0; 2], [0.0; 2]));
    }

    #[test]
    fn each_count_has_its_name() {
        let counts = Counts { packets: 1, lost: 2, gaps: 3, jumps: 4 };
        let input =
            SoundInput { signal: Signal::Ok, delay_ms: 147, packets: 1, lost: 2, gaps: 3, underruns: 4 };
        assert_eq!(counted(TIMING, true, counts), input);
        assert_eq!(counted(TIMING, false, counts).signal, Signal::Lost);
        assert_eq!(counted(TIMING, false, Counts::default()).signal, Signal::Off);
    }

    #[test]
    fn a_delay_that_the_tape_does_not_have_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let start = |sound_ms| {
            let place = Place::Iface("no-such-net".into());
            Dante::start(config.clone(), place, Timing { sound_ms, ..TIMING })
                .map(drop)
                .map_err(|e| e.to_string())
        };
        for right in [55, 9000] {
            assert_eq!(start(right), Ok(()));
        }
        // The first ones are heard before they came, the others when they are not kept any more.
        for wrong in [0, 20, 54, 9001, 10_100] {
            assert!(start(wrong).is_err(), "{wrong} ms");
        }
    }

    #[test]
    fn it_waits_for_its_network() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let place = || Place::Iface("no-such-net".into());
        let dante = Dante::start(config.clone(), place(), TIMING).unwrap();
        assert_eq!(dante.input().signal, Signal::Off);
        assert_eq!(dante.sound(Slot(53_956_800_000)), [[0.0; 2]; PICTURE]);
        assert!(Dante::start(config.rx(["L"]), place(), TIMING).is_err(), "one channel is not enough");
    }
}
