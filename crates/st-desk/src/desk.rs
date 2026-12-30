use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use st_api::{Ask, Changed, Command, Failed, Inputs, Outcome, Outputs, Settings, State, StreamerApi};
use st_core::{News, Now, Refused, Setup, Streamer, Wanted, check};
use tokio::sync::broadcast;
use tracing::warn;
use wstack_state::{Change, Done, Request, Watch};

use crate::memory::{Memory, Remembered};

/// So many changes may wait for a client that is slow. After that it gets the whole state anew.
const CHANGES: usize = 256;

/// Whoever counts what comes and what goes out. It is asked only when somebody wants to know it.
pub trait Counts {
    fn inputs(&self) -> Inputs;

    fn outputs(&self) -> Outputs;
}

pub struct Desk {
    streamer: Streamer,
    /// The fields of the state as the clients know them.
    told: Map<String, Value>,
    changes: broadcast::Sender<Change>,
    /// None when nothing is kept.
    kept: Option<Kept>,
}

/// Two files, because a damaged one of the two must not take the other with it.
struct Kept {
    wanted: Memory<Wanted>,
    /// Gets only what somebody has saved. So what comes with streamer can be another value in a newer one.
    /// None stands there when they were damaged and nobody has saved any since.
    settings: Memory<Option<Usable>>,
}

/// Settings that streamer would take from a client. A file with others is a damaged one.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Settings")]
struct Usable(Settings);

impl TryFrom<Settings> for Usable {
    type Error = Refused;

    fn try_from(settings: Settings) -> Result<Self, Refused> {
        check(&settings).map(|()| Self(settings))
    }
}

impl Desk {
    /// Goes on with what is kept in this folder, or begins anew when there is nothing.
    pub fn open(mut setup: Setup, folder: Option<PathBuf>, now: Now) -> io::Result<Self> {
        let (mut kept, mut wanted, mut settings) = (None, Remembered::Nothing, Remembered::Nothing);
        if let Some(folder) = folder {
            let files =
                (Memory::open(folder.join("wanted.json"))?, Memory::open(folder.join("settings.json"))?);
            (wanted, settings) = (files.0.1, files.1.1);
            kept = Some(Kept { wanted: files.0.0, settings: files.1.0 });
        }
        let wanted = match wanted {
            Remembered::Kept(wanted) => wanted,
            Remembered::Nothing => Wanted::default(),
            Remembered::Lost => Wanted { is_forgotten: true, ..Wanted::default() },
        };
        let are_lost = match settings {
            Remembered::Nothing => false,
            Remembered::Kept(Some(Usable(settings))) => {
                setup.fade_ms = settings.fade_ms;
                false
            }
            Remembered::Kept(None) | Remembered::Lost => true,
        };
        let mut streamer = Streamer::new(setup, wanted, now);
        if let (true, Some(kept)) = (are_lost, &mut kept) {
            streamer.hear(News::SettingsLost, now);
            kept.settings.keep(None, now);
        }
        let told = fields(streamer.state());
        Ok(Self { streamer, told, changes: broadcast::channel(CHANGES).0, kept })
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
        if let Some(kept) = &mut self.kept {
            kept.wanted.keep(self.streamer.wanted(), now);
            // Both are asked, because each also counts its time.
            let is_behind = kept.wanted.is_behind(now) | kept.settings.is_behind(now);
            self.hear(News::Kept(!is_behind), now);
        }
    }

    pub fn hear(&mut self, news: News, now: Now) {
        self.streamer.hear(news, now);
        self.tell();
    }

    /// Does what the server asks for.
    pub fn serve(&mut self, request: Request<StreamerApi>, now: Now, counts: &impl Counts) {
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
            Request::Ask { ask: Ask::Settings, reply } => reply.send(&self.streamer.settings()),
            Request::Ask { ask: Ask::Inputs, reply } => reply.send(&counts.inputs()),
            Request::Ask { ask: Ask::Outputs, reply } => reply.send(&counts.outputs()),
            Request::Ask { ask: Ask::Change { was, new, client }, reply } => {
                reply.send(&self.change(&was, new, client.as_deref().unwrap_or_default(), now));
            }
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

    fn change(&mut self, was: &Settings, new: Settings, client: &str, now: Now) -> Changed {
        if *was != self.streamer.settings() {
            return Changed::Stale;
        }
        if let Err(refused) = self.streamer.change(&new, client, now) {
            return Changed::Refused { code: refused.code(), message: refused.to_string() };
        }
        self.tell();
        if let Some(kept) = &mut self.kept {
            kept.settings.keep(Some(Usable(new)), now);
        }
        Changed::Done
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
