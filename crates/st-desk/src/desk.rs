use std::io;
use std::path::PathBuf;

use serde_json::{Map, Value};
use st_api::{Command, Failed, Outcome, State, StreamerApi};
use st_core::{News, Now, Setup, Streamer, Wanted};
use tokio::sync::broadcast;
use tracing::warn;
use wstack_state::{Change, Done, Request, Watch};

use crate::memory::{Memory, Remembered};

/// So many changes may wait for a client that is slow. After that it gets the whole state anew.
const CHANGES: usize = 256;

pub struct Desk {
    streamer: Streamer,
    /// The fields of the state as the clients know them.
    told: Map<String, Value>,
    changes: broadcast::Sender<Change>,
    /// None when nothing is kept.
    memory: Option<Memory>,
}

impl Desk {
    /// Goes on with what is remembered in this file, or begins anew when there is none.
    pub fn open(setup: Setup, file: Option<PathBuf>, now: Now) -> io::Result<Self> {
        let (memory, remembered) = match file.map(Memory::open).transpose()? {
            Some((memory, remembered)) => (Some(memory), remembered),
            None => (None, Remembered::Nothing),
        };
        let wanted = match remembered {
            Remembered::Wanted(wanted) => wanted,
            Remembered::Nothing => Wanted::default(),
            Remembered::Lost => Wanted { is_forgotten: true, ..Wanted::default() },
        };
        let streamer = Streamer::new(setup, wanted, now);
        let told = fields(streamer.state());
        Ok(Self { streamer, told, changes: broadcast::channel(CHANGES).0, memory })
    }

    pub fn state(&self) -> &State {
        self.streamer.state()
    }

    pub fn wanted(&self) -> Wanted {
        self.streamer.wanted()
    }

    /// Moves to this time. To be called for every picture.
    pub fn step(&mut self, now: Now) {
        self.streamer.step(now);
        self.tell();
        if let Some(memory) = &mut self.memory {
            memory.keep(self.streamer.wanted(), now);
            let is_kept = !memory.is_behind(now);
            self.hear(News::Kept(is_kept), now);
        }
    }

    pub fn hear(&mut self, news: News, now: Now) {
        self.streamer.hear(news, now);
        self.tell();
    }

    /// Does what the server asks for.
    pub fn serve(&mut self, request: Request<StreamerApi>, now: Now) {
        if request.is_abandoned() {
            return warn!("left out, nobody waits for it: {request:?}");
        }
        // Whoever asked may be gone, and that is no failure.
        match request {
            Request::Command { command, client, reply } => {
                let outcome = self.work(&command, client.as_deref().unwrap_or_default(), now);
                let _ = reply.send(outcome);
            }
            Request::Watch { reply } => {
                let _ = reply.send(Watch { state: self.state().clone(), changes: self.changes.subscribe() });
            }
            Request::Told { told, .. } => match told {},
            Request::Ask { ask, .. } => match ask {},
        }
    }

    fn work(&mut self, command: &Command, client: &str, now: Now) -> Outcome {
        let done = self.streamer.apply(command, client, now);
        self.tell();
        match done {
            Ok(done) => Outcome::Done(Done { warning: done.warning, ..Done::at(done.rev) }),
            Err(refused) => Failed::new(refused.code(), refused.to_string()).into(),
        }
    }

    /// Tells the clients what is different since the last time. A call of the rules makes one change at most.
    fn tell(&mut self) {
        let state = self.streamer.state();
        if self.told.get("rev").and_then(Value::as_u64) == Some(state.rev) {
            return;
        }
        let (rev, at_ms) = (state.rev, Some(state.at_ms));
        let new = fields(state);
        let is_new = |(name, value): &(&String, &Value)| {
            !["rev", "atMs"].contains(&name.as_str()) && self.told.get(*name) != Some(value)
        };
        let set = new.iter().filter(is_new).map(|(name, value)| (name.clone(), value.clone())).collect();
        self.told = new;
        // Nobody listens when no client is there.
        let _ = self.changes.send(Change { rev, at_ms, set });
    }
}

fn fields(state: &State) -> Map<String, Value> {
    match serde_json::to_value(state) {
        Ok(Value::Object(fields)) => fields,
        other => unreachable!("the state is an object: {other:?}"),
    }
}
