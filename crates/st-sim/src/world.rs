use std::collections::BTreeMap;
use std::mem::take;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use st_api::{Computer, Inputs, Outputs, Signal, SourceId};
use st_beside::back::{Back, Comes};
use st_core::{News, Now, Wanted};
use st_desk::Counts;

use crate::arrivals::Arrivals;
use crate::departures::{Departures, well};
use crate::{Missing, Trouble};

/// How long restreamer takes to accept a broadcast, in ms.
const GREETING_MS: u64 = 300;

/// Where the recordings are said to be.
const FOLDER: &str = "/recordings";

/// What a test makes happen.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Something of what goes out goes wrong.
    Trouble(Trouble),
    /// The computer is like this from now on.
    Computer(Computer),
}

/// What is around streamer: the pictures, restreamer and the disk. All is well until a test says something else.
#[derive(Clone, Debug)]
pub struct World {
    /// As a test has them.
    signals: BTreeMap<SourceId, Signal>,
    /// PRE and POST without an address.
    absent: Vec<SourceId>,
    /// Those of which streamer has not heard yet how they are.
    news: Vec<SourceId>,
    /// As streamer heard last how the sound of the strih comes.
    heard: Option<Signal>,
    arrivals: Arrivals,
    departures: Departures,
    computer: Computer,
    is_restreamer_up: bool,
    is_disk_well: bool,
    /// The hours that still fit on the disk, and whether streamer has heard it.
    room: (u32, bool),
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
            absent: vec![],
            news: SourceId::ALL.into(),
            heard: None,
            arrivals: Arrivals::new(box_name, now),
            departures: Departures::new(box_name, now),
            computer: well(now.wall_ms),
            is_restreamer_up: true,
            is_disk_well: true,
            room: (40, false),
            broadcast: None,
            recording: None,
            zone,
        }
    }

    pub fn pretend(&mut self, pretended: Pretended, now: Now) {
        match pretended {
            Pretended::Signal(source, signal) => {
                if source == SourceId::Pro {
                    self.arrivals.picture = signal;
                }
                self.signals.insert(source, signal);
                self.news.push(source);
            }
            Pretended::Missing(missing) => self.arrivals.miss(missing),
            Pretended::Restreamer(is_up) => self.is_restreamer_up = is_up,
            Pretended::Disk(is_well) => self.is_disk_well = is_well,
            Pretended::Room(hours) => self.room = (hours, false),
            Pretended::Trouble(trouble) => self.departures.trouble(trouble, now),
            Pretended::Computer(computer) => self.computer = computer,
        }
    }

    /// Whether PRE and POST have an address. One without is black.
    pub fn pages(&mut self, are: [bool; 2]) {
        for (source, is_there) in [SourceId::Pre, SourceId::Post].into_iter().zip(are) {
            if self.absent.contains(&source) != is_there {
                continue;
            }
            self.absent.retain(|it| *it != source);
            self.absent.extend((!is_there).then_some(source));
            self.news.push(source);
        }
    }

    /// Does what is wanted now, and gives what streamer hears of it. To be asked again and again.
    pub fn follow(&mut self, wanted: &Wanted, now: Now) -> Vec<News> {
        self.arrivals.follow(now);
        let signal = |source| match self.absent.contains(&source) {
            true => Signal::Off,
            false => self.signals[&source],
        };
        let mut news: Vec<_> =
            take(&mut self.news).into_iter().map(|source| News::Signal(source, signal(source))).collect();
        let sound = self.arrivals.sound;
        news.extend((self.heard.replace(sound) != Some(sound)).then_some(News::Sound(sound)));
        news.extend(self.broadcast(wanted, now.run_ms));
        news.extend(self.record(wanted, now.wall_ms).into_iter().flatten());
        let is_heard = std::mem::replace(&mut self.room.1, true);
        news.extend((!is_heard).then_some(News::Room(Some(self.room.0))));
        let takes = self.broadcast.map(|air| air.is_connected);
        let file = self.recording.as_ref().and_then(|recording| recording.file.as_deref());
        news.extend(self.departures.follow(now, takes, file).then_some(News::LeftOut));
        news
    }

    /// The output as it comes back in a slot. `sound` is what there is to hear.
    pub fn back(&self, at_ns: i64, sound: impl FnOnce() -> Vec<[f32; 2]>) -> Back {
        let comes = match self.broadcast.map(|air| air.is_connected) {
            Some(true) => Comes::FromRestreamer,
            Some(false) if !self.is_restreamer_up => Comes::No,
            // Until the broadcast comes back it is what the encoders write.
            _ => Comes::FromEngine,
        };
        self.departures.back(at_ns, comes, sound)
    }

    /// How the computer is.
    pub fn computer(&self) -> &Computer {
        &self.computer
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

impl Counts for World {
    fn inputs(&self) -> Inputs {
        self.arrivals.inputs()
    }

    fn outputs(&self) -> Outputs {
        self.departures.outputs(self.room.0)
    }
}
