//! What would have gone out by now, and how the computer would be.

use st_api::{
    BroadcastSent, Computer, DanteOutput, Load, NdiOutput, Outputs, PicturesMade, Program, ProgramId,
    RecordingWritten, Runs, Signal,
};
use st_core::Now;

use crate::arrivals::place;

/// What the picture and the sound of one place are encoded in: 19.32 Mbit in a second.
const BYTES: u64 = 80_500;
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
    /// Inside, none is a computer that does not send it.
    pub dante: Option<Option<DanteOutput>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Departures {
    since_ms: u64,
    /// The place on the grid up to which all is counted.
    counted: u64,
    pictures: PicturesMade,
    late: u64,
    left_out: u64,
    sent: u64,
    /// The file that is written, and how long it is.
    file: Option<(String, u64)>,
    ndi: Option<NdiOutput>,
    dante: Option<DanteOutput>,
}

impl Departures {
    pub fn new(box_name: &str, now: Now) -> Self {
        let name = format!("{} (stream)", box_name.to_uppercase());
        let channels = ["PGM L", "PGM R"].map(Into::into);
        Self {
            since_ms: now.wall_ms,
            counted: place(now),
            pictures: PicturesMade { takes_ms: Some(21), ..PicturesMade::default() },
            late: 0,
            left_out: 0,
            sent: 0,
            file: None,
            ndi: Some(NdiOutput { name, signal: Signal::Ok, receivers: 2, error: None }),
            dante: Some(DanteOutput { channels, signal: Signal::Ok, is_taken: true, silent: 0 }),
        }
    }

    pub fn trouble(&mut self, trouble: Trouble) {
        self.late = self.late.saturating_add(trouble.late);
        self.left_out = self.left_out.saturating_add(trouble.left_out);
        self.ndi = trouble.ndi.unwrap_or(self.ndi.take());
        self.dante = trouble.dante.unwrap_or(self.dante.take());
    }

    /// `is_connected` says whether restreamer takes the broadcast, and `file` which one is written. Says whether a
    /// picture was left out.
    pub fn follow(&mut self, now: Now, is_connected: bool, file: Option<&str>) -> bool {
        let new = place(now).saturating_sub(self.counted);
        self.counted += new;
        let left_out = new.min(self.left_out);
        self.left_out -= left_out;
        let made = new - left_out;
        let late = made.min(self.late);
        self.late -= late;
        self.pictures.made += made;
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
            broadcast: BroadcastSent { width: 3840, height: 2160, bytes: self.sent, left_out: 0 },
            recording: RecordingWritten {
                bytes: self.file.as_ref().map(|(_, length)| *length),
                free_bytes: Some(u64::from(hours).saturating_mul(HOUR).saturating_add(KEPT)),
                left_out: 0,
            },
            ndi: self.ndi.clone(),
            dante: self.dante.clone(),
        }
    }
}

/// A computer that is well, on which all programs were started at this time.
pub fn well(since_ms: u64) -> Computer {
    let load = |percent, celsius| Load { percent: Some(percent), celsius: Some(celsius) };
    let runs = |id| Program { id, state: Runs::Runs, since_ms: Some(since_ms), restarts: 0 };
    Computer { processor: load(34, 61), card: load(41, 58), programs: ProgramId::ALL.map(runs).into() }
}
