//! What would have come from the strih by now.

use std::mem::take;

use st_api::{Inputs, PictureInput, Quality, Resends, Signal, SoundInput, Way};
use st_core::Now;

/// Places on the grid in a second.
const PLACES: u64 = 30;
/// Samples of the sound for one place, and in one packet: 48,000 and 3,000 packets in a second.
const SAMPLES: u64 = 1600;
const PACKET: u64 = 16;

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
    pub sound: Signal,
    /// So many of the next pictures and samples are not to come.
    pictures_to_miss: u64,
    samples_to_miss: u64,
    /// The places since the last picture. They are lost when another one comes, because the strih went on sending.
    gap: u64,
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
            pictures_to_miss: 0,
            samples_to_miss: 0,
            gap: 0,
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
        self.pictures_to_miss = self.pictures_to_miss.saturating_add(missing.pictures);
        self.samples_to_miss = self.samples_to_miss.saturating_add(missing.samples);
        self.sound = missing.sound.unwrap_or(self.sound);
    }

    pub fn follow(&mut self, now: Now) {
        let new = place(now).saturating_sub(self.counted);
        self.counted += new;
        self.pictures(new);
        self.sound(new * SAMPLES);
    }

    fn pictures(&mut self, new: u64) {
        let missing = match self.picture {
            Signal::Ok | Signal::Late => new.min(self.pictures_to_miss),
            Signal::Lost => new,
            Signal::Off | Signal::Unknown => return,
        };
        self.pictures_to_miss = self.pictures_to_miss.saturating_sub(missing);
        self.gap += missing;
        self.repeated += missing;
        let came = new - missing;
        if came > 0 {
            self.received += came;
            self.lost += take(&mut self.gap);
        }
        if self.picture == Signal::Late {
            self.dropped += came;
            self.repeated += came;
        } else {
            self.shown += came;
        }
    }

    fn sound(&mut self, new: u64) {
        let missing = match self.sound {
            Signal::Ok | Signal::Late => new.min(self.samples_to_miss),
            Signal::Lost => new,
            Signal::Off | Signal::Unknown => return,
        };
        self.samples_to_miss = self.samples_to_miss.saturating_sub(missing);
        self.samples_lost += missing;
        self.packets += (new - missing) / PACKET;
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
            has_signal: None,
            shown: self.shown,
            repeated: self.repeated,
            dropped: self.dropped,
            surplus: None,
            off_clock: 0,
            latency_ms: Some(893),
            quality: (self.picture == Signal::Ok).then_some(Quality { bits_per_pixel: 8, lowest_in_hour: 8 }),
            resends: Some(Resends { resend_hold_ms: 800, ..Resends::default() }),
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

/// The place on the grid at this time.
pub(crate) fn place(now: Now) -> u64 {
    now.run_ms * PLACES / 1000
}
