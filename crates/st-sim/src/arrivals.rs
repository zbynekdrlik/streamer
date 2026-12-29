//! What would have come from the strih by now.

use st_api::{Inputs, PictureInput, Resends, Signal, SoundInput, Way};
use st_core::Now;

/// Places on the grid in a second.
const PLACES: u64 = 30;
/// Samples and packets of the sound for one place: 48,000 and 3,000 in a second.
const SAMPLES: u64 = 1600;
const PACKETS: u64 = 100;

/// Something that a test wants to be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    pub pictures: u64,
    pub samples: u64,
    /// From now on, for the sound.
    pub sound: Option<Signal>,
}

#[derive(Clone, Debug)]
pub(crate) struct Arrivals {
    from: String,
    since_ms: u64,
    /// The place on the grid up to which all is counted.
    counted: u64,
    pub picture: Signal,
    sound: Signal,
    received: u64,
    lost: u64,
    shown: u64,
    repeated: u64,
    dropped: u64,
    packets: u64,
    samples_lost: u64,
}

impl Arrivals {
    /// `stream-snv` gets its picture from `strih-snv`.
    pub fn new(box_name: &str, now: Now) -> Self {
        let house = box_name.strip_prefix("stream-").unwrap_or(box_name);
        Self {
            from: format!("strih-{house}"),
            since_ms: now.wall_ms,
            counted: place(now),
            picture: Signal::Ok,
            sound: Signal::Ok,
            received: 0,
            lost: 0,
            shown: 0,
            repeated: 0,
            dropped: 0,
            packets: 0,
            samples_lost: 0,
        }
    }

    pub fn miss(&mut self, missing: Missing) {
        self.lost += missing.pictures;
        self.repeated += missing.pictures;
        self.samples_lost += missing.samples;
        self.sound = missing.sound.unwrap_or(self.sound);
    }

    pub fn follow(&mut self, now: Now) {
        let new = place(now).saturating_sub(self.counted);
        self.counted += new;
        match self.picture {
            Signal::Ok => {
                self.received += new;
                self.shown += new;
            }
            Signal::Late => {
                self.received += new;
                self.dropped += new;
                self.repeated += new;
            }
            Signal::Lost => self.repeated += new,
            Signal::Off | Signal::Unknown => {}
        }
        match self.sound {
            Signal::Ok => self.packets += new * PACKETS,
            Signal::Lost => self.samples_lost += new * SAMPLES,
            _ => {}
        }
    }

    pub fn inputs(&self) -> Inputs {
        let picture = PictureInput {
            from: self.from.clone(),
            way: Way::JpegXs,
            signal: self.picture,
            received: self.received,
            damaged: Some(0),
            lost: Some(self.lost),
            left_out: None,
            shown: self.shown,
            repeated: self.repeated,
            dropped: self.dropped,
            surplus: None,
            off_clock: 0,
            latency_ms: Some(910),
            resends: Some(Resends { resend_hold_ms: 893, ..Resends::default() }),
        };
        let sound = SoundInput {
            signal: self.sound,
            delay_ms: 147,
            packets: self.packets,
            lost: self.samples_lost,
            gaps: 0,
            underruns: 0,
        };
        Inputs { since_ms: self.since_ms, picture: Some(picture), sound: Some(sound) }
    }
}

fn place(now: Now) -> u64 {
    now.run_ms * PLACES / 1000
}
