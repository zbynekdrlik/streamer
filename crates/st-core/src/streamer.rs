use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use st_api::{
    API_VERSION, Alert, AlertCode, Command, OnAir, Signal, Source, SourceId, State, TransitionKind, Warning,
    Writing,
};

use crate::Refused;
use crate::broadcast::Air;
use crate::recording::Tape;
use crate::switch::{Switch, length};

/// What streamer starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub version: String,
    /// The name of the computer on the rig.
    pub box_name: String,
    /// How long a fade takes when the command does not say it.
    pub fade_ms: u32,
    /// The names of the clients through which people work. Every other one is a tool, also one without a name.
    pub people: Vec<String>,
}

/// What people wanted last. Kept on the disk, so that after a restart in the middle of a service all goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    pub program: SourceId,
    pub preview: SourceId,
    pub broadcast: bool,
    #[serde(default)]
    pub broadcast_by: Option<String>,
    #[serde(default)]
    pub broadcast_since_ms: Option<u64>,
    pub recording: bool,
    #[serde(default)]
    pub recording_by: Option<String>,
    #[serde(default)]
    pub recording_ends_at_ms: Option<u64>,
}

impl Default for Wanted {
    fn default() -> Self {
        Self {
            program: SourceId::Pre,
            preview: SourceId::Pro,
            broadcast: false,
            broadcast_by: None,
            broadcast_since_ms: None,
            recording: false,
            recording_by: None,
            recording_ends_at_ms: None,
        }
    }
}

/// What the other parts of streamer say about themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Signal(SourceId, Signal),
    /// Whether restreamer takes the broadcast.
    Connected(bool),
    /// The recording is written into this file.
    Recorded(String),
    /// The recording cannot be written.
    NotRecorded,
}

/// A command was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Done {
    /// The number of the state after it.
    pub rev: u64,
    pub warning: Option<Warning>,
}

/// The whole of streamer without pictures.
#[derive(Clone, Debug)]
pub struct Streamer {
    setup: Setup,
    now: u64,
    switch: Switch,
    air: Air,
    tape: Tape,
    signals: BTreeMap<SourceId, Signal>,
    /// As the clients know it.
    state: State,
}

impl Streamer {
    /// Goes on with what was wanted. What the file should not have is replaced by what a new streamer begins with.
    pub fn new(setup: Setup, wanted: Wanted, now: u64) -> Self {
        let usual = Wanted::default();
        let is_known = |source| SourceId::ALL.contains(&source);
        let is_whole =
            is_known(wanted.program) && is_known(wanted.preview) && wanted.program != wanted.preview;
        let (program, preview) = match is_whole {
            true => (wanted.program, wanted.preview),
            false => (usual.program, usual.preview),
        };
        let switch = Switch::new(program, preview);
        let air = Air::wanted(wanted.broadcast, wanted.broadcast_by, wanted.broadcast_since_ms);
        let tape = Tape::wanted(wanted.recording, wanted.recording_by, wanted.recording_ends_at_ms);
        let signals = SourceId::ALL.map(|source| (source, Signal::Off)).into();
        let state = show(&setup, &switch, &air, &tape, &signals);
        let mut streamer = Self { setup, now, switch, air, tape, signals, state };
        streamer.state.at_ms = now;
        streamer.step(now);
        streamer
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn wanted(&self) -> Wanted {
        Wanted {
            program: self.switch.program,
            preview: self.switch.preview,
            broadcast: self.air.on,
            broadcast_by: self.air.by.clone(),
            broadcast_since_ms: self.air.since_ms,
            recording: self.tape.on,
            recording_by: self.tape.by.clone(),
            recording_ends_at_ms: self.tape.ends_at_ms,
        }
    }

    /// Moves to this time: a fade reaches its end, and so does a recording. Says whether the state changed.
    pub fn step(&mut self, now: u64) -> bool {
        self.move_to(now);
        self.commit()
    }

    /// Hears how something stands. Says whether the state changed.
    pub fn hear(&mut self, news: News, now: u64) -> bool {
        self.move_to(now);
        match news {
            News::Signal(source, signal) => {
                if let Some(known) = self.signals.get_mut(&source) {
                    *known = signal;
                }
            }
            News::Connected(is_connected) => self.air.set_connected(is_connected),
            News::Recorded(file) => self.tape.set_file(Ok(file)),
            News::NotRecorded => self.tape.set_file(Err(())),
        }
        self.commit()
    }

    /// Does a command of the client with this name.
    pub fn apply(&mut self, command: &Command, client: &str, now: u64) -> Result<Done, Refused> {
        self.move_to(now);
        let before = (self.switch.program, self.air.on);
        let done = self.work(command, client);
        if done.is_ok() {
            self.follow(before);
        }
        // Time has gone on also when the command was refused.
        self.commit();
        let warning = done?.then_some(Warning::NoSignal);
        Ok(Done { rev: self.state.rev, warning })
    }

    /// Says whether it put something without a picture on the air.
    fn work(&mut self, command: &Command, client: &str) -> Result<bool, Refused> {
        match *command {
            Command::Preview(a) => {
                self.may_cut(a.source, client)?;
                self.may_go_out(a.source)?;
                self.switch.show_next(a.source);
                Ok(false)
            }
            Command::Take(a) if a.kind == TransitionKind::Cut && self.switch.is_fading() => {
                self.may_cut(self.switch.program, client)?;
                self.switch.end_fade();
                Ok(false)
            }
            Command::Take(a) => self.change_to(self.switch.preview, a.kind, a.duration_ms, client),
            Command::Program(a) => self.change_to(a.source, a.kind, a.duration_ms, client),
            Command::Broadcast(a) => {
                self.air.ask(a.on.resolve(self.air.on), client, self.now);
                Ok(false)
            }
            Command::Recording(a) => {
                match a.on.resolve(self.tape.on) {
                    true => self.tape.begin(Some(client)),
                    false => self.tape.end(Some(client)),
                }
                Ok(false)
            }
        }
    }

    fn change_to(
        &mut self,
        source: SourceId,
        kind: TransitionKind,
        wanted_ms: Option<u32>,
        client: &str,
    ) -> Result<bool, Refused> {
        self.may_cut(source, client)?;
        self.may_go_out(source)?;
        let fade_ms = length(kind, wanted_ms, self.setup.fade_ms)?;
        let is_there = source == self.switch.program;
        if fade_ms.is_some() && self.switch.is_fading() {
            // Asked for the same again, all is well already.
            return if is_there { Ok(false) } else { Err(Refused::TransitionActive) };
        }
        self.switch.change_to(source, fade_ms, self.now);
        Ok(!is_there && self.signals.get(&source) != Some(&Signal::Ok))
    }

    /// No tool ever selects PRO (the owner's rule for OBS, 27.9.2026), and none takes it from the people: neither off
    /// the air, nor out of the preview during a broadcast. After a service PRO stays in the preview, and that does
    /// not stop a test of the rig.
    fn may_cut(&self, source: SourceId, client: &str) -> Result<(), Refused> {
        if !SourceId::ALL.contains(&source) {
            return Err(Refused::UnknownSource);
        }
        let is_person = self.setup.people.iter().any(|name| name == client);
        let is_next = self.air.on && self.switch.preview == SourceId::Pro;
        let touches_pro = source == SourceId::Pro || self.switch.program == SourceId::Pro || is_next;
        if touches_pro && !is_person { Err(Refused::PeopleOnly) } else { Ok(()) }
    }

    /// TEST stays away from a service, in the preview too: one press more would send it out.
    fn may_go_out(&self, source: SourceId) -> Result<(), Refused> {
        let on_air = self.switch.program;
        let is_service = self.air.on && on_air != SourceId::Test;
        if source == SourceId::Test && is_service { Err(Refused::InService(on_air)) } else { Ok(()) }
    }

    /// The recording follows the program and the broadcast by itself.
    fn follow(&mut self, (program, on): (SourceId, bool)) {
        let came = |source| self.switch.program == source && program != source;
        let has_begun = self.air.on && !on;
        let has_ended = !self.air.on && on;
        if self.air.on && (came(SourceId::Pro) || has_begun && self.switch.program == SourceId::Pro) {
            self.tape.begin(None);
        }
        if has_ended || self.air.on && came(SourceId::Post) {
            self.tape.end_later(self.now);
        }
    }

    fn move_to(&mut self, now: u64) {
        // A clock that was set back does not take anything back.
        self.now = self.now.max(now);
        self.switch.step(self.now);
        self.tape.step(self.now);
    }

    /// Gives the state its next number when anything in it is different.
    fn commit(&mut self) -> bool {
        let mut new = show(&self.setup, &self.switch, &self.air, &self.tape, &self.signals);
        (new.rev, new.at_ms) = (self.state.rev, self.state.at_ms);
        if new == self.state {
            return false;
        }
        (new.rev, new.at_ms) = (self.state.rev + 1, self.now);
        self.state = new;
        true
    }
}

fn show(
    setup: &Setup,
    switch: &Switch,
    air: &Air,
    tape: &Tape,
    signals: &BTreeMap<SourceId, Signal>,
) -> State {
    let sources = signals.iter().map(|(&id, &signal)| Source { id, name: id.name().into(), signal });
    let mut state = State {
        api: API_VERSION,
        version: setup.version.clone(),
        box_name: setup.box_name.clone(),
        rev: 0,
        at_ms: 0,
        program: switch.program,
        preview: switch.preview,
        transition: switch.transition,
        fade_ms: setup.fade_ms,
        sources: sources.collect(),
        broadcast: air.state(),
        recording: tape.state(),
        alerts: Vec::new(),
    };
    state.alerts = alerts(&state);
    state
}

fn alerts(state: &State) -> Vec<Alert> {
    let mut alerts = Vec::new();
    for (source, place) in [(state.program, "vysiela sa"), (state.preview, "je v náhľade")] {
        let is_missing = |s: &Source| s.id == source && s.signal != Signal::Ok;
        if state.sources.iter().any(is_missing) {
            let text = format!("{} nemá obraz ({place})", source.name());
            alerts.push(Alert { code: AlertCode::NoPicture, source: Some(source), text });
        }
    }
    if state.broadcast.state == OnAir::Retrying {
        let text = "Vysielanie vypadlo, streamer sa pripája znova".into();
        alerts.push(Alert { code: AlertCode::BroadcastDown, source: None, text });
    }
    if state.recording.state == Writing::Failed {
        let text = "Nahrávanie nejde, streamer to skúša znova".into();
        alerts.push(Alert { code: AlertCode::RecordingFailed, source: None, text });
    }
    alerts
}
