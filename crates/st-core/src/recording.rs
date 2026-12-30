use serde::{Deserialize, Serialize};
use st_api::{Recording, Settings, Writing};

use crate::Now;

/// What is to be recorded. This is what a restart needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WantedRecording {
    pub on: bool,
    /// None when streamer did it by its own rule.
    pub by: Option<String>,
    /// When it was asked for, in ms since 1970.
    pub since_ms: Option<u64>,
    /// When it ends by itself, in ms since 1970.
    pub ends_at_ms: Option<u64>,
    /// How long that was when it was set.
    pub tail_ms: Option<u32>,
    /// How many times it has begun. What is told about an earlier one does not count.
    pub run: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Tape {
    pub wanted: WantedRecording,
    /// The same end as in the wanted, in the time that never goes back.
    ends_at_run_ms: Option<u64>,
    written: Written,
    /// So many whole hours still fit on the disk. None while nobody knows it.
    pub fits_hours: Option<u32>,
    /// The path of the last file that is complete.
    pub finished: Option<String>,
}

#[derive(Clone, Debug)]
enum Written {
    NotYet,
    Into(String),
    Failed,
}

impl Tape {
    /// An end that was set before a restart is not further away than it was then, whatever the clock says now.
    pub fn new(wanted: WantedRecording, now: Now) -> Self {
        let most = wanted.tail_ms.unwrap_or(*Settings::TAIL_MS.end());
        let left = |end: u64| end.saturating_sub(now.wall_ms).min(most.into());
        let ends_at_run_ms = wanted.ends_at_ms.filter(|_| wanted.on).map(|end| now.run_ms + left(end));
        Self { wanted, ends_at_run_ms, written: Written::NotYet, fits_hours: None, finished: None }
    }

    /// `by` is none when streamer does it by its own rule. One that runs already goes on, without an end.
    pub fn begin(&mut self, by: Option<&str>, now: Now) {
        if self.wanted.on {
            (self.wanted.ends_at_ms, self.wanted.tail_ms) = (None, None);
            self.ends_at_run_ms = None;
        } else {
            self.become_new(by, Some(now.wall_ms));
        }
    }

    pub fn end(&mut self, by: Option<&str>) {
        self.become_new(by, None);
    }

    /// It runs since then, or not at all.
    fn become_new(&mut self, by: Option<&str>, since_ms: Option<u64>) {
        let on = since_ms.is_some();
        let run = self.wanted.run + u64::from(on);
        self.wanted =
            WantedRecording { on, by: by.map(Into::into), since_ms, ends_at_ms: None, tail_ms: None, run };
        self.ends_at_run_ms = None;
        self.written = Written::NotYet;
    }

    /// The earlier end counts.
    pub fn end_later(&mut self, tail_ms: u32, now: Now) {
        if self.wanted.on && self.ends_at_run_ms.is_none() {
            self.wanted.ends_at_ms = Some(now.wall_ms + u64::from(tail_ms));
            self.wanted.tail_ms = Some(tail_ms);
            self.ends_at_run_ms = Some(now.run_ms + u64::from(tail_ms));
        }
    }

    pub fn step(&mut self, now: Now) {
        if self.ends_at_run_ms.is_some_and(|end| now.run_ms >= end) {
            self.end(None);
        }
    }

    /// Hears what is written: the file, or that it does not go.
    pub fn set_file(&mut self, run: u64, file: Option<String>) {
        if run == self.wanted.run {
            self.written = file.map_or(Written::Failed, Written::Into);
        }
    }

    pub fn state(&self) -> Recording {
        let (state, file) = match &self.written {
            _ if !self.wanted.on => (Writing::Off, None),
            Written::NotYet => (Writing::Starting, None),
            Written::Into(file) => (Writing::Writing, Some(file.clone())),
            Written::Failed => (Writing::Failed, None),
        };
        Recording {
            on: self.wanted.on,
            by: self.wanted.by.clone(),
            since_ms: self.wanted.since_ms.filter(|_| self.wanted.on),
            ends_at_ms: self.wanted.ends_at_ms,
            state,
            file,
            fits_hours: self.fits_hours,
            finished: self.finished.clone(),
        }
    }
}
