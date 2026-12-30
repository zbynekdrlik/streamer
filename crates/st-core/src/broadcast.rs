use serde::{Deserialize, Serialize};
use st_api::{Broadcast, OnAir};

use crate::Now;

/// So long restreamer may take to accept a broadcast before the operator hears of it.
pub(crate) const PATIENCE_MS: u64 = 10_000;

/// What was asked for. This is what a restart needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WantedBroadcast {
    pub on: bool,
    /// None when streamer did it by its own rule.
    pub by: Option<String>,
    pub since_ms: Option<u64>,
    /// How many times it has begun. What is told about an earlier one does not count.
    pub run: u64,
}

/// The broadcast, and what the connection to restreamer does.
#[derive(Clone, Debug)]
pub(crate) struct Air {
    pub wanted: WantedBroadcast,
    connection: Connection,
    /// The address of restreamer. None while nobody has said it.
    pub to: Option<String>,
}

#[derive(Clone, Copy, Debug)]
enum Connection {
    /// Not yet, since then.
    Awaited {
        since_ms: u64,
        is_late: bool,
    },
    Live,
    Lost,
}

impl Air {
    pub fn new(wanted: WantedBroadcast, now: Now) -> Self {
        Self { wanted, connection: Connection::Awaited { since_ms: now.run_ms, is_late: false }, to: None }
    }

    /// Begins or ends it. `by` is none when streamer does it by its own rule.
    pub fn ask(&mut self, on: bool, by: Option<&str>, now: Now) {
        let run = self.wanted.run + u64::from(on);
        let wanted = WantedBroadcast { on, by: by.map(Into::into), since_ms: Some(now.wall_ms), run };
        *self = Self { to: self.to.take(), ..Self::new(wanted, now) };
    }

    pub fn set_connected(&mut self, run: u64, is_connected: bool) {
        if run != self.wanted.run {
            return;
        }
        self.connection = match (is_connected, self.connection) {
            (true, _) => Connection::Live,
            (false, Connection::Live) => Connection::Lost,
            (false, other) => other,
        };
    }

    pub fn step(&mut self, now: Now) {
        if let Connection::Awaited { since_ms, is_late } = &mut self.connection {
            *is_late = now.run_ms >= *since_ms + PATIENCE_MS;
        }
    }

    /// Whether it is to run and the viewers get nothing, and not only since a moment ago.
    pub fn is_down(&self) -> bool {
        let is_down = matches!(self.connection, Connection::Lost | Connection::Awaited { is_late: true, .. });
        self.wanted.on && is_down
    }

    pub fn state(&self) -> Broadcast {
        let state = match self.connection {
            _ if !self.wanted.on => OnAir::Off,
            Connection::Awaited { .. } => OnAir::Connecting,
            Connection::Live => OnAir::Live,
            Connection::Lost => OnAir::Retrying,
        };
        let WantedBroadcast { on, by, since_ms, .. } = self.wanted.clone();
        Broadcast { on, by, since_ms, state, to: self.to.clone() }
    }
}
