use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use st_api::{
    Ask, Changed, Command, Failed, Inputs, Outcome, Outputs, Settings, SettingsArgs, State, StreamerApi,
};
use st_core::{News, Now, Refused, Setup, Streamer, Wanted, check};
use tokio::sync::broadcast;
use tracing::{info, warn};
use wstack_state::{Change, Done, Request, Watch};

use crate::memory::{Memory, Remembered};

/// So many changes may wait for a client that is slow. After that it gets the whole state anew.
const CHANGES: usize = 256;

/// How long after the end a start still goes on with what was on, in ms. A power cut or a repair in the middle of a
/// service is shorter, and what was on the air at the last service must not come back by itself.
const SAME_SERVICE_MS: u64 = 3_600_000;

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
    /// What holds where nobody has changed it.
    usual: Settings,
    /// None when nothing is kept.
    kept: Option<Kept>,
}

/// Two files, because a damaged one of the two must not take the other with it.
struct Kept {
    wanted: Memory<Wanted>,
    /// Gets only what somebody has changed. So the computer can say something else for all that nobody has.
    /// None stands there when they were damaged and nobody has saved any since.
    settings: Memory<Option<Usable>>,
}

/// Settings that streamer would take from a client. A file with others is a damaged one.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SettingsArgs")]
struct Usable(SettingsArgs);

impl TryFrom<SettingsArgs> for Usable {
    type Error = Refused;

    fn try_from(mut settings: SettingsArgs) -> Result<Self, Refused> {
        // Until 0.15.0 the smallest one was 55.
        settings.sound_ms = settings.sound_ms.map(|it| it.max(*Settings::SOUND_MS.start()));
        check(&settings).map(|()| Self(settings))
    }
}

impl Desk {
    /// Goes on with what is kept in this folder, or begins anew when there is nothing or streamer ended long ago. It
    /// fails when the settings of the setup cannot be used.
    pub fn open(mut setup: Setup, folder: Option<PathBuf>, now: Now) -> io::Result<Self> {
        let usual = setup.settings.clone();
        check(&usual.clone().into()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let (mut kept, mut wanted, mut settings) = (None, Remembered::Nothing, Remembered::Nothing);
        if let Some(folder) = folder {
            let files = (
                Memory::open_alive(folder.join("wanted.json"))?,
                Memory::open(folder.join("settings.json"))?,
            );
            (wanted, settings) = (files.0.1, files.1.1);
            kept = Some(Kept { wanted: files.0.0, settings: files.1.0 });
        }
        // Nobody knows how long ago it was when the clock was put back. Then a service goes on.
        let is_same_service = |ended_ms: u64| now.wall_ms.saturating_sub(ended_ms) <= SAME_SERVICE_MS;
        let ended_ms = kept.as_ref().and_then(|kept| kept.wanted.ended_ms());
        let wanted = match wanted {
            Remembered::Kept(wanted) if ended_ms.is_none_or(is_same_service) => wanted,
            Remembered::Kept(old) => {
                info!(program = ?old.program, broadcast = old.broadcast.on, "what was on is too long ago, it begins anew");
                if let Some(Err(e)) = kept.as_ref().map(|kept| kept.wanted.forget()) {
                    warn!("what was on stays on the disk until something new is written: {e}");
                }
                Wanted::default()
            }
            Remembered::Nothing => Wanted::default(),
            Remembered::Lost => Wanted { is_forgotten: true, ..Wanted::default() },
        };
        let are_lost = match settings {
            Remembered::Nothing => false,
            Remembered::Kept(Some(Usable(settings))) => {
                setup.settings = setup.settings.with(&settings);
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
        Ok(Self { streamer, told, changes: broadcast::channel(CHANGES).0, usual, kept })
    }

    pub fn state(&self) -> &State {
        self.streamer.state()
    }

    pub fn wanted(&self) -> Wanted {
        self.streamer.wanted()
    }

    pub fn settings(&self) -> &Settings {
        self.streamer.settings()
    }

    /// How many times PRE and POST were to be loaded anew.
    pub fn reloads(&self) -> [u32; 2] {
        self.streamer.reloads()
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
            Request::Ask { ask: Ask::Settings, reply } => reply.send(self.streamer.settings()),
            Request::Ask { ask: Ask::Inputs, reply } => reply.send(&counts.inputs()),
            Request::Ask { ask: Ask::Outputs, reply } => reply.send(&counts.outputs()),
            Request::Ask { ask: Ask::Change { was, new, client }, reply } => {
                reply.send(&self.change(&was, new, client.as_deref().unwrap_or_default(), now));
            }
            Request::Ask { ask: Ask::IsPerson { client }, reply } => {
                reply.send(&self.streamer.is_person(&client));
            }
        }
    }

    fn work(&mut self, command: &Command, client: &str, now: Now) -> Outcome {
        let before = matches!(command, Command::Settings(_)).then(|| self.streamer.settings().clone());
        let done = self.streamer.apply(command, client, now);
        self.tell();
        if let (Some(before), Ok(_)) = (before, &done) {
            let settings = self.streamer.settings();
            let words = |args: SettingsArgs| serde_json::to_string(&args).unwrap_or_default();
            // An address that somebody wrote over is in no other place.
            if *settings != before {
                let (new, old) = (words(settings.unlike(&before)), words(before.unlike(settings)));
                info!(client, "the settings are {new}, before {old}");
            }
            if let Some(kept) = &mut self.kept {
                kept.settings.keep(Some(Usable(settings.unlike(&self.usual))), now);
            }
        }
        match done {
            Ok(done) => Outcome::Done(Done { warning: done.warning, ..Done::at(done.rev) }),
            Err(refused) => Failed::new(refused.code(), refused.to_string()).into(),
        }
    }

    fn change(&mut self, was: &Settings, new: Settings, client: &str, now: Now) -> Changed {
        if was != self.streamer.settings() {
            return Changed::Stale;
        }
        match self.work(&Command::Settings(new.into()), client, now) {
            Outcome::Done(_) => Changed::Done,
            Outcome::Failed(Failed { error, .. }) => {
                Changed::Refused { code: error.code, message: error.message }
            }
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
