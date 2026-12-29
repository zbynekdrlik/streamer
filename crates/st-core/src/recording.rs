use st_api::{Recording, Writing};

/// So long after POST came on the air, or after the broadcast ended, the recording ends.
pub(crate) const TAIL_MS: u64 = 30_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct Tape {
    pub on: bool,
    pub by: Option<String>,
    pub ends_at_ms: Option<u64>,
    file: Option<String>,
    has_failed: bool,
}

impl Tape {
    pub fn wanted(on: bool, by: Option<String>, ends_at_ms: Option<u64>) -> Self {
        Self { on, by, ends_at_ms, ..Self::default() }
    }

    /// `by` is none when streamer does it by its own rule. One that runs already goes on, without an end.
    pub fn begin(&mut self, by: Option<&str>) {
        self.ends_at_ms = None;
        if !self.on {
            *self = Self::wanted(true, by.map(Into::into), None);
        }
    }

    pub fn end(&mut self, by: Option<&str>) {
        if self.on {
            *self = Self::wanted(false, by.map(Into::into), None);
        }
    }

    /// The earlier end counts.
    pub fn end_later(&mut self, now: u64) {
        if self.on {
            let end = now + TAIL_MS;
            self.ends_at_ms = Some(self.ends_at_ms.map_or(end, |before| before.min(end)));
        }
    }

    pub fn step(&mut self, now: u64) {
        if self.ends_at_ms.is_some_and(|end| now >= end) {
            self.end(None);
        }
    }

    /// Says what is written: the file, or that it does not go. What comes from a recording that nobody wants any more
    /// does not count.
    pub fn set_file(&mut self, file: Result<String, ()>) {
        if self.on {
            self.has_failed = file.is_err();
            self.file = file.ok();
        }
    }

    pub fn state(&self) -> Recording {
        let state = match (self.on, &self.file, self.has_failed) {
            (false, _, _) => Writing::Off,
            (true, Some(_), _) => Writing::Writing,
            (true, None, true) => Writing::Failed,
            (true, None, false) => Writing::Starting,
        };
        Recording {
            on: self.on,
            by: self.by.clone(),
            ends_at_ms: self.ends_at_ms,
            state,
            file: self.file.clone(),
        }
    }
}
