//! What would have gone out by now, and how the computer would be.

use std::time::Duration;

use st_api::{
    BroadcastSent, Computer, Encoding, Load, NdiOutput, Outputs, PictureEncoding, PicturesMade, Program,
    ProgramId, RecordingWritten, Runs, Signal, SoundEncoding,
};
use st_beside::back::{Back, Comes, Counts as Faults};
use st_core::{Minute, Now};

use crate::arrivals::place;

/// What the picture and the sound of one place are encoded in: 19.32 Mbit in a second.
const BYTES: u64 = 80_500;
/// Those of the picture alone, and how long it takes.
const PICTURE: usize = 79_166;
const TAKES_MS: u32 = 21;
const HOUR: u64 = BYTES * 30 * 3600;
/// What has to stay free on the disk.
const KEPT: u64 = 5_000_000_000;

/// What a test wants to go wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trouble {
    /// So many of the next pictures are made after their time, and so many not at all.
    pub late: u64,
    pub left_out: u64,
    /// From now on. Inside, none is a `streamer-ndi` that says nothing.
    pub ndi: Option<Option<NdiOutput>>,
    /// So much more is wrong with the output that comes back.
    pub back: Faults,
}

#[derive(Clone, Debug)]
pub(crate) struct Departures {
    since_ms: u64,
    /// The place on the grid up to which all is counted.
    counted: u64,
    pictures: PicturesMade,
    late: u64,
    left_out: u64,
    minute: Minute,
    sent: u64,
    /// Whether restreamer takes it, and how often it took it no more.
    is_connected: bool,
    outages: u32,
    /// The file that is written, and how long it is.
    file: Option<(String, u64)>,
    ndi: Option<NdiOutput>,
    back: Faults,
    fault_at_ms: u64,
    unseen_at_ms: u64,
}

impl Departures {
    pub fn new(box_name: &str, now: Now) -> Self {
        let name = format!("{} (stream)", box_name.to_uppercase());
        Self {
            since_ms: now.wall_ms,
            counted: place(now),
            pictures: PicturesMade { takes_ms: Some(TAKES_MS), ..PicturesMade::default() },
            late: 0,
            left_out: 0,
            minute: Minute::default(),
            sent: 0,
            is_connected: false,
            outages: 0,
            file: None,
            ndi: Some(NdiOutput { name, signal: Signal::Ok, receivers: 2, error: None }),
            back: Faults::default(),
            fault_at_ms: 0,
            unseen_at_ms: 0,
        }
    }

    pub fn trouble(&mut self, trouble: Trouble, now: Now) {
        self.late = self.late.saturating_add(trouble.late);
        self.left_out = self.left_out.saturating_add(trouble.left_out);
        self.ndi = trouble.ndi.unwrap_or(self.ndi.take());
        self.back.add(trouble.back);
        if trouble.back.faults() > 0 {
            self.fault_at_ms = now.wall_ms;
        }
        if trouble.back.unseen > 0 {
            self.unseen_at_ms = now.wall_ms;
        }
    }

    /// `takes` says whether restreamer takes the broadcast, and is none while nothing is broadcast. `file` is the one that
    /// is written. Says whether a picture was left out.
    pub fn follow(&mut self, now: Now, takes: Option<bool>, file: Option<&str>) -> bool {
        let new = place(now).saturating_sub(self.counted);
        let left_out = new.min(self.left_out);
        for place in self.counted..self.counted + new {
            match place < self.counted + left_out {
                true => self.minute.left_out(place as i64),
                false => self.minute.made(place as i64, took(place), PICTURE),
            }
        }
        self.counted += new;
        let is_connected = takes == Some(true);
        self.outages += u32::from(self.is_connected && takes == Some(false));
        self.is_connected = is_connected;
        self.left_out -= left_out;
        let made = new - left_out;
        let late = made.min(self.late);
        self.late -= late;
        self.pictures.made += made;
        if takes != Some(false) {
            self.back.pictures += made;
        }
        self.pictures.late += late;
        self.pictures.left_out += left_out;
        if left_out > 0 {
            self.pictures.left_out_at_ms = Some(now.wall_ms);
        }
        if is_connected {
            self.sent += made * BYTES;
        }
        self.file = file.map(|file| {
            let before = self.file.take().filter(|(name, _)| name == file).map_or(0, |(_, length)| length);
            (file.into(), before + made * BYTES)
        });
        left_out > 0
    }

    /// While so many hours of a recording still fit on the disk.
    pub fn outputs(&self, hours: u32) -> Outputs {
        Outputs {
            since_ms: self.since_ms,
            pictures: self.pictures,
            seconds: self.minute.seconds(),
            encoding: Some(encoding()),
            broadcast: BroadcastSent {
                width: 3840,
                height: 2160,
                bytes: self.sent,
                outages: self.outages,
                ..BroadcastSent::default()
            },
            recording: RecordingWritten {
                bytes: self.file.as_ref().map(|(_, length)| *length),
                free_bytes: Some(u64::from(hours).saturating_mul(HOUR).saturating_add(KEPT)),
                left_out: 0,
            },
            ndi: self.ndi.clone(),
            // The server hears it from whoever takes the output back, as on a stream computer.
            back: None,
        }
    }

    /// The output as it comes back.
    pub fn back(&self, at_ns: i64, comes: Comes, sound: impl FnOnce() -> Vec<[f32; 2]>) -> Back {
        let sound = if comes == Comes::No { Vec::new() } else { sound() };
        let Self { since_ms, fault_at_ms, unseen_at_ms, .. } = *self;
        Back { since_ms, at_ns, comes, counts: self.back, fault_at_ms, unseen_at_ms, sound }
    }
}

/// Not always the same, so that a page can be seen to go on.
fn took(place: u64) -> Duration {
    Duration::from_millis([21, 23, 22, 26, 21][(place / 30 % 5) as usize])
}

fn encoding() -> Encoding {
    let picture = PictureEncoding {
        codec: "H.264 High".into(),
        by: "streamer-sim".into(),
        width: 3840,
        height: 2160,
        per_second: 30,
        kbit: 19_000,
        key_ms: 2000,
    };
    Encoding { picture, sound: SoundEncoding { codec: "AAC-LC".into(), kbit: 320, hz: 48_000, channels: 2 } }
}

/// A computer that is well, on which all programs were started at this time.
pub fn well(since_ms: u64) -> Computer {
    let load = |percent, celsius| Load { percent: Some(percent), celsius: Some(celsius) };
    let runs = |id| Program { id, state: Runs::Runs, since_ms: Some(since_ms), restarts: 0 };
    Computer {
        processor: load(34, 61),
        card: load(41, 58),
        memory_percent: Some(36),
        clock_locked: Some(true),
        programs: ProgramId::ALL.map(runs).into(),
    }
}
