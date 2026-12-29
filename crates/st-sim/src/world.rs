use std::mem::take;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use st_api::{Inputs, Signal, SourceId};
use st_core::{News, Now, Wanted};

use crate::Missing;
use crate::arrivals::Arrivals;

/// How long restreamer takes to accept a broadcast, in ms.
const GREETING_MS: u64 = 300;

/// Where the recordings are said to be.
const FOLDER: &str = "/recordings";

/// What a test makes happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pretended {
    Signal(SourceId, Signal),
    /// Something of the strih's picture and sound does not come.
    Missing(Missing),
    /// Whether restreamer takes a broadcast.
    Restreamer(bool),
    /// Whether a recording can be written.
    Disk(bool),
    /// So many hours of a recording still fit on the disk.
    Room(u32),
}

/// What is around streamer: the pictures, restreamer and the disk. All is well until a test says something else.
#[derive(Clone, Debug)]
pub struct World {
    /// What streamer has not heard yet.
    signals: Vec<(SourceId, Signal)>,
    arrivals: Arrivals,
    is_restreamer_up: bool,
    is_disk_well: bool,
    /// The hours that still fit on the disk, when streamer has not heard it yet.
    room: Option<u32>,
    broadcast: Option<Broadcast>,
    recording: Option<Recording>,
    zone: TimeZone,
}

#[derive(Clone, Copy, Debug)]
struct Broadcast {
    run: u64,
    /// Since when restreamer could take it.
    since_ms: u64,
    is_connected: bool,
}

#[derive(Clone, Debug)]
struct Recording {
    run: u64,
    /// None while it cannot be written.
    file: Option<String>,
}

impl World {
    /// Around the computer with this name. `zone` is for the names of the files.
    pub fn new(box_name: &str, zone: TimeZone, now: Now) -> Self {
        Self {
            signals: SourceId::ALL.map(|source| (source, Signal::Ok)).into(),
            arrivals: Arrivals::new(box_name, now),
            is_restreamer_up: true,
            is_disk_well: true,
            room: Some(40),
            broadcast: None,
            recording: None,
            zone,
        }
    }

    pub fn pretend(&mut self, pretended: Pretended) {
        match pretended {
            Pretended::Signal(source, signal) => {
                if source == SourceId::Pro {
                    self.arrivals.picture = signal;
                }
                self.signals.push((source, signal));
            }
            Pretended::Missing(missing) => self.arrivals.miss(missing),
            Pretended::Restreamer(is_up) => self.is_restreamer_up = is_up,
            Pretended::Disk(is_well) => self.is_disk_well = is_well,
            Pretended::Room(hours) => self.room = Some(hours),
        }
    }

    /// Does what is wanted now, and gives what streamer hears of it. To be asked again and again.
    pub fn follow(&mut self, wanted: &Wanted, now: Now) -> Vec<News> {
        self.arrivals.follow(now);
        let signals = take(&mut self.signals).into_iter();
        let mut news: Vec<_> = signals.map(|(source, signal)| News::Signal(source, signal)).collect();
        news.extend(self.broadcast(wanted, now.run_ms));
        news.extend(self.record(wanted, now.wall_ms).into_iter().flatten());
        news.extend(self.room.take().map(|hours| News::Room(Some(hours))));
        news
    }

    /// What has come from the strih until now.
    pub fn inputs(&self) -> Inputs {
        self.arrivals.inputs()
    }

    fn broadcast(&mut self, wanted: &Wanted, now_ms: u64) -> Option<News> {
        let run = wanted.broadcast.run;
        if !wanted.broadcast.on {
            self.broadcast = None;
            return None;
        }
        let new = Broadcast { run, since_ms: now_ms, is_connected: false };
        let mut air = self.broadcast.filter(|air| air.run == run).unwrap_or(new);
        if !self.is_restreamer_up {
            air.since_ms = now_ms;
        }
        let is_connected = self.is_restreamer_up && now_ms >= air.since_ms + GREETING_MS;
        let is_news = is_connected != air.is_connected;
        air.is_connected = is_connected;
        self.broadcast = Some(air);
        is_news.then_some(News::Connected { run, is_connected })
    }

    /// What is told of the one that ended, and of the one that is wanted.
    fn record(&mut self, wanted: &Wanted, now_ms: u64) -> [Option<News>; 2] {
        let (is_on, run) = (wanted.recording.on, wanted.recording.run);
        let ended = self.recording.take_if(|last| !is_on || last.run != run).and_then(|last| last.file);
        let finished = ended.map(|file| News::Finished(format!("{FOLDER}/{file}")));
        let is_told = |last: &Recording| last.file.is_some() == self.is_disk_well;
        if !is_on || self.recording.as_ref().is_some_and(is_told) {
            return [finished, None];
        }
        let file = self.is_disk_well.then(|| self.file(now_ms));
        self.recording = Some(Recording { run, file: file.clone() });
        [finished, Some(News::Recorded { run, file })]
    }

    /// After a fault of the disk the recording goes on in a new file, so its name is the time when it begins.
    fn file(&self, now_ms: u64) -> String {
        let time = i64::try_from(now_ms).ok().and_then(|ms| Timestamp::from_millisecond(ms).ok());
        let time = time.unwrap_or_default().to_zoned_datetime(self.zone.clone());
        time.strftime("%Y-%m-%d %H-%M-%S.mkv").to_string()
    }
}
