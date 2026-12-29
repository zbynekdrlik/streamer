use st_api::{Broadcast, OnAir};

/// What was asked for, and what the connection to restreamer does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Air {
    pub on: bool,
    pub by: Option<String>,
    pub since_ms: Option<u64>,
    is_connected: bool,
    /// Since it was asked for.
    has_been_live: bool,
}

impl Air {
    pub fn wanted(on: bool, by: Option<String>, since_ms: Option<u64>) -> Self {
        Self { on, by, since_ms, ..Self::default() }
    }

    /// Who asks for the same again changes nothing, and the first one stays named.
    pub fn ask(&mut self, on: bool, by: &str, now: u64) {
        if on != self.on {
            *self = Self::wanted(on, Some(by.into()), Some(now));
        }
    }

    /// Says what the connection does. What still comes from one that nobody wants any more does not count.
    pub fn set_connected(&mut self, is_connected: bool) {
        self.is_connected = self.on && is_connected;
        self.has_been_live |= self.is_connected;
    }

    pub fn state(&self) -> Broadcast {
        let state = match (self.on, self.is_connected, self.has_been_live) {
            (false, _, _) => OnAir::Off,
            (true, true, _) => OnAir::Live,
            (true, false, true) => OnAir::Retrying,
            (true, false, false) => OnAir::Connecting,
        };
        Broadcast { on: self.on, by: self.by.clone(), since_ms: self.since_ms, state }
    }
}
