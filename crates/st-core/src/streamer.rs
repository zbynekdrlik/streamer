use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use st_api::{
    API_VERSION, Alert, AlertCode, Command, Settings, SettingsArgs, Signal, Source, SourceId, State,
    TransitionKind, Warning, Writing,
};

use crate::broadcast::{Air, WantedBroadcast};
use crate::gaps::Gaps;
use crate::recording::{Tape, WantedRecording};
use crate::switch::{Switch, length};
use crate::{Now, Refused, check};

/// What streamer starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub version: String,
    /// The name of the computer on the rig.
    pub box_name: String,
    /// What holds until somebody changes it.
    pub settings: Settings,
    /// The names of the clients through which people work. Every other one is a tool, also one without a name.
    pub people: Vec<String>,
}

/// What is wanted now. Kept on the disk, so that after a restart in the middle of a service all goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub program: SourceId,
    pub preview: SourceId,
    #[serde(default)]
    pub broadcast: WantedBroadcast,
    #[serde(default)]
    pub recording: WantedRecording,
    /// What was wanted before could not be read, and no person has done anything since. Then what is on the air is
    /// not what somebody wants.
    #[serde(default)]
    pub is_forgotten: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Self {
            program: SourceId::Pre,
            preview: SourceId::Post,
            broadcast: WantedBroadcast::default(),
            recording: WantedRecording::default(),
            is_forgotten: false,
        }
    }
}

/// What the other parts of streamer say about themselves. `run` is the number of the broadcast or of the recording
/// that they work for ([`Wanted`]): one that ended a moment ago may still say something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Signal(SourceId, Signal),
    /// How the sound of the strih comes.
    Sound(Signal),
    /// There was no time for a picture, so it is missing in what goes out.
    LeftOut,
    /// Whether restreamer takes the broadcast.
    Connected {
        run: u64,
        is_connected: bool,
    },
    /// The file into which the recording is written. None when it cannot be written.
    Recorded {
        run: u64,
        file: Option<String>,
    },
    /// The address and the port to which every broadcast goes.
    GoesTo(String),
    /// This file is complete. The path is a whole one.
    Finished(String),
    /// So many whole hours of a recording still fit on the disk. None while nobody knows it.
    Room(Option<u32>),
    /// Whether what is wanted gets to the disk.
    Kept(bool),
    /// The settings on the disk cannot be used.
    SettingsLost,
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
    now: Now,
    switch: Switch,
    air: Air,
    tape: Tape,
    signals: BTreeMap<SourceId, Signal>,
    sound: Signal,
    gaps: Gaps,
    is_forgotten: bool,
    is_kept: bool,
    are_settings_lost: bool,
    /// How many times PRE and POST were to be loaded anew.
    reloads: [u32; 2],
    /// As the clients know it.
    state: State,
}

/// Whose a broadcast or a recording is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// It is not on.
    Nobodys,
    /// A tool began it.
    Tests,
    /// A person began it or made it their own, or streamer began it for a service.
    Peoples,
}

impl Streamer {
    /// Goes on with what was wanted. What cannot be is replaced by what a new streamer begins with.
    pub fn new(mut setup: Setup, wanted: Wanted, now: Now) -> Self {
        // A client that does not say its name is not a person.
        setup.people.retain(|name| !name.trim().is_empty());
        let usual = Wanted::default();
        let is_known = |source| SourceId::ALL.contains(&source);
        let is_whole =
            is_known(wanted.program) && is_known(wanted.preview) && wanted.program != wanted.preview;
        let (program, preview) = match is_whole {
            true => (wanted.program, wanted.preview),
            false => (usual.program, usual.preview),
        };
        let switch = Switch::new(program, preview);
        let air = Air::new(wanted.broadcast, now);
        let mut tape = Tape::new(wanted.recording, now);
        tape.step(now);
        let signals = SourceId::ALL.map(|source| (source, Signal::Off)).into();
        let mut state = show(&setup, &switch, &air, &tape, &signals);
        let is_forgotten = wanted.is_forgotten || !is_whole;
        let faults = Faults { is_forgotten, is_silent: true, ..Faults::default() };
        state.alerts = alerts(&state, faults);
        state.at_ms = now.wall_ms;
        Self {
            setup,
            now,
            switch,
            air,
            tape,
            signals,
            sound: Signal::Off,
            gaps: Gaps::default(),
            is_forgotten,
            is_kept: true,
            are_settings_lost: false,
            reloads: [0; 2],
            state,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn wanted(&self) -> Wanted {
        Wanted {
            program: self.switch.program,
            preview: self.switch.preview,
            broadcast: self.air.wanted.clone(),
            recording: self.tape.wanted.clone(),
            is_forgotten: self.is_forgotten,
        }
    }

    /// Moves to this time: a fade reaches its end, and so does a recording. Says whether the state changed.
    pub fn step(&mut self, now: Now) -> bool {
        self.move_to(now);
        self.commit()
    }

    /// Hears how something stands. Says whether the state changed.
    pub fn hear(&mut self, news: News, now: Now) -> bool {
        self.move_to(now);
        match news {
            News::Signal(source, signal) => {
                self.signals.entry(source).and_modify(|known| *known = signal);
            }
            News::Sound(signal) => self.sound = signal,
            News::LeftOut => self.gaps.sees(now.run_ms),
            News::Connected { run, is_connected } => self.air.set_connected(run, is_connected),
            News::Recorded { run, file } => self.tape.set_file(run, file),
            News::GoesTo(address) => self.air.to = Some(address),
            News::Finished(path) => self.tape.finished = Some(path),
            News::Room(hours) => self.tape.fits_hours = hours,
            News::Kept(is_kept) => self.is_kept = is_kept,
            News::SettingsLost => self.are_settings_lost = true,
        }
        self.commit()
    }

    pub fn settings(&self) -> &Settings {
        &self.setup.settings
    }

    /// How many times PRE and POST were to be loaded anew.
    pub fn reloads(&self) -> [u32; 2] {
        self.reloads
    }

    /// Takes all of them, or none. While people work, a tool changes nothing here either: the next press of the Stream
    /// Deck would do something else.
    fn change(&mut self, args: &SettingsArgs, client: &str) -> Result<(), Refused> {
        check(args)?;
        let new = self.setup.settings.clone().with(args);
        if new != self.setup.settings && self.is_held() && !self.is_person(client) {
            return Err(Refused::PeopleOnly);
        }
        self.setup.settings = new;
        self.are_settings_lost = false;
        Ok(())
    }

    fn reload(&mut self, source: SourceId, client: &str) -> Result<(), Refused> {
        let Settings { pre, post, .. } = &self.setup.settings;
        let page = match source {
            SourceId::Pre if !pre.is_empty() => 0,
            SourceId::Post if !post.is_empty() => 1,
            _ => return Err(Refused::NoPage),
        };
        if self.is_held() && !self.is_person(client) {
            return Err(Refused::PeopleOnly);
        }
        self.reloads[page] += 1;
        Ok(())
    }

    /// Does a command of the client with this name.
    pub fn apply(&mut self, command: &Command, client: &str, now: Now) -> Result<Done, Refused> {
        self.move_to(now);
        let before = (self.switch.program, self.air_is());
        let done = self.work(command, client);
        if done.is_ok() {
            self.end_test(before.0);
            self.follow(before);
            // Whoever sets something up has not looked at what is on the air.
            let is_setup = matches!(command, Command::Settings(_) | Command::Reload(_));
            self.is_forgotten &= is_setup || !self.is_person(client);
        }
        // Time has gone on also when the command was refused.
        self.commit();
        let warning = done?.then_some(Warning::NoSignal);
        Ok(Done { rev: self.state.rev, warning })
    }

    /// Says whether it put something without a picture on the air.
    fn work(&mut self, command: &Command, client: &str) -> Result<bool, Refused> {
        match *command {
            Command::Settings(ref args) => self.change(args, client).map(|()| false),
            Command::Reload(a) => self.reload(a.source, client).map(|()| false),
            Command::Preview(a) => {
                let is_there = self.switch.program == a.source || self.switch.preview == a.source;
                self.may_cut(a.source, !is_there, client)?;
                self.may_go_out(a.source)?;
                self.switch.show_next(a.source);
                Ok(false)
            }
            Command::Take(a) if a.kind == TransitionKind::Cut && self.switch.is_fading() => {
                self.may_cut(self.switch.program, true, client)?;
                self.switch.end_fade();
                Ok(false)
            }
            Command::Take(a) => self.change_to(self.switch.preview, a.kind, a.duration_ms, client),
            Command::Program(a) => self.change_to(a.source, a.kind, a.duration_ms, client),
            Command::Broadcast(a) => {
                let on = a.on.resolve(self.air.wanted.on);
                if on != self.air.wanted.on {
                    self.may_run(self.air_is(), client)?;
                    self.air.ask(on, Some(client), self.now);
                } else if self.takes_over(self.air_is(), client) {
                    self.air.wanted.by = Some(client.into());
                }
                Ok(false)
            }
            Command::Recording(a) => {
                let on = a.on.resolve(self.tape.wanted.on);
                // One that is to end soon is asked to go on.
                if on != self.tape.wanted.on || on && self.tape.wanted.ends_at_ms.is_some() {
                    self.may_run(self.tape_is(), client)?;
                    if on { self.tape.begin(Some(client), self.now) } else { self.tape.end(Some(client)) }
                }
                if self.takes_over(self.tape_is(), client) {
                    self.tape.wanted.by = Some(client.into());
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
        let is_there = source == self.switch.program;
        self.may_cut(source, !is_there || self.switch.is_fading(), client)?;
        self.may_go_out(source)?;
        let fade_ms = length(kind, wanted_ms, self.setup.settings.fade_ms)?;
        if fade_ms.is_some() && self.switch.is_fading() {
            // Asked for the same again, all is well already.
            return if is_there { Ok(false) } else { Err(Refused::TransitionActive) };
        }
        self.switch.change_to(source, fade_ms, self.now);
        Ok(!is_there && self.signals.get(&source) != Some(&Signal::Ok))
    }

    /// Whether people work through the client with this name.
    pub fn is_person(&self, client: &str) -> bool {
        self.setup.people.iter().any(|name| name == client)
    }

    fn air_is(&self) -> Whose {
        self.whose(self.air.wanted.on, self.air.wanted.by.as_deref())
    }

    fn tape_is(&self) -> Whose {
        self.whose(self.tape.wanted.on, self.tape.wanted.by.as_deref())
    }

    fn whose(&self, on: bool, by: Option<&str>) -> Whose {
        match by {
            _ if !on => Whose::Nobodys,
            Some(by) if !self.is_person(by) => Whose::Tests,
            _ => Whose::Peoples,
        }
    }

    /// Whether this client makes its own what a tool began.
    fn takes_over(&self, whose: Whose, client: &str) -> bool {
        whose == Whose::Tests && self.is_person(client)
    }

    /// No tool ever selects PRO (the owner's rule for OBS, 27.9.2026), and none takes it off the air. While anything
    /// is broadcast or recorded no tool changes the picture, not even in its own test: it first ends what it began.
    /// After a service PRO stays in the preview, and that does not stop a test of the rig.
    fn may_cut(&self, source: SourceId, is_change: bool, client: &str) -> Result<(), Refused> {
        if !SourceId::ALL.contains(&source) {
            return Err(Refused::UnknownSource);
        }
        let is_for_people = source == SourceId::Pro || is_change && self.is_held();
        if is_for_people && !self.is_person(client) { Err(Refused::PeopleOnly) } else { Ok(()) }
    }

    /// Whether PRO is on the air or anything is broadcast or recorded.
    fn is_held(&self) -> bool {
        self.is_seen(SourceId::Pro) || self.air.wanted.on || self.tape.wanted.on
    }

    /// A tool begins and ends only the broadcast and the recording of a test, never one that people have.
    fn may_run(&self, whose: Whose, client: &str) -> Result<(), Refused> {
        let is_on_air = self.switch.program == SourceId::Test && !self.is_seen(SourceId::Pro);
        let is_test = is_on_air && whose != Whose::Peoples;
        if is_test || self.is_person(client) { Ok(()) } else { Err(Refused::PeopleOnly) }
    }

    /// Whether it is on the air now, also when it only fades away.
    fn is_seen(&self, source: SourceId) -> bool {
        self.switch.program == source || self.switch.transition.from == Some(source)
    }

    /// TEST stays away from a service, in the preview too: one press more would send it out.
    fn may_go_out(&self, source: SourceId) -> Result<(), Refused> {
        let on_air = self.switch.program;
        let is_service = self.air.wanted.on && on_air != SourceId::Test;
        if source == SourceId::Test && is_service { Err(Refused::InService(on_air)) } else { Ok(()) }
    }

    /// What a tool began ends when TEST, which was the program, leaves the air: nothing else goes out into the event of
    /// the test, and nothing of it runs on when nobody looks.
    fn end_test(&mut self, program: SourceId) {
        if program != SourceId::Test || self.switch.program == program {
            return;
        }
        if self.tape_is() == Whose::Tests {
            self.tape.end(None);
        }
        if self.air_is() == Whose::Tests {
            self.air.ask(false, None, self.now);
        }
    }

    /// The recording follows the program and the broadcast by itself. A test is no service: its end is none for the
    /// recording that people have.
    fn follow(&mut self, (program, air): (SourceId, Whose)) {
        let on = self.air.wanted.on;
        let came = |source| self.switch.program == source && program != source;
        let has_begun = on && air == Whose::Nobodys;
        let has_ended = !on
            && match air {
                Whose::Nobodys => false,
                Whose::Tests if program == SourceId::Test => self.tape_is() == Whose::Tests,
                // Who began it need not be a person any more, after a restart with other settings.
                _ => true,
            };
        if on && came(SourceId::Pro) || has_begun && self.switch.program == SourceId::Pro {
            self.tape.begin(None, self.now);
        }
        if has_ended || on && came(SourceId::Post) {
            self.tape.end_later(self.setup.settings.tail_ms, self.now);
        }
    }

    fn move_to(&mut self, now: Now) {
        self.now = now;
        self.switch.step(now);
        self.air.step(now);
        self.tape.step(now);
    }

    /// Gives the state its next number when anything in it is different.
    fn commit(&mut self) -> bool {
        let mut new = show(&self.setup, &self.switch, &self.air, &self.tape, &self.signals);
        let faults = Faults {
            is_silent: self.sound != Signal::Ok,
            is_slow: self.gaps.are_many(self.now.run_ms),
            is_down: self.air.is_down(),
            is_forgotten: self.is_forgotten,
            is_unkept: !self.is_kept,
            are_settings_lost: self.are_settings_lost,
        };
        new.alerts = alerts(&new, faults);
        (new.rev, new.at_ms) = (self.state.rev, self.state.at_ms);
        if new == self.state {
            return false;
        }
        (new.rev, new.at_ms) = (self.state.rev + 1, self.now.wall_ms);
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
    State {
        api: API_VERSION,
        version: setup.version.clone(),
        box_name: setup.box_name.clone(),
        rev: 0,
        at_ms: 0,
        program: switch.program,
        preview: switch.preview,
        transition: switch.transition,
        fade_ms: setup.settings.fade_ms,
        settings: Some(setup.settings.clone()),
        sources: sources.collect(),
        broadcast: air.state(),
        recording: tape.state(),
        alerts: Vec::new(),
    }
}

/// What is wrong and is not seen in the state itself.
#[derive(Clone, Copy, Debug, Default)]
struct Faults {
    /// The sound of the strih does not come, or too late.
    is_silent: bool,
    /// The computer had no time for pictures, again and again.
    is_slow: bool,
    is_down: bool,
    is_forgotten: bool,
    is_unkept: bool,
    are_settings_lost: bool,
}

/// The longest service, that of the last evening of the year, takes seven hours.
const FEW_HOURS: u32 = 8;

/// Who has room for one shows the first, so what the viewers and the archive do not get comes before everything else.
fn alerts(state: &State, faults: Faults) -> Vec<Alert> {
    let mut alerts = Vec::new();
    if faults.is_down {
        let text = "Vysielanie nejde von, streamer sa pripája znova".into();
        alerts.push(Alert { code: AlertCode::BroadcastDown, source: None, text });
    }
    if state.recording.state == Writing::Failed {
        let text = "Nahrávanie nejde, streamer to skúša znova".into();
        alerts.push(Alert { code: AlertCode::RecordingFailed, source: None, text });
    }
    if faults.is_forgotten {
        let text = "Streamer nevie, čo išlo von pred reštartom. Skontroluj, čo sa vysiela".into();
        alerts.push(Alert { code: AlertCode::Forgotten, source: None, text });
    }
    alerts.extend(missing(state, faults, state.program, "vysiela sa"));
    if faults.is_slow {
        let text = "Počítač nestíha, opakovane chýbajú obrazy".into();
        alerts.push(Alert { code: AlertCode::PicturesMissing, source: None, text });
    }
    alerts.extend(missing(state, faults, state.preview, "je v náhľade"));
    if let Some(hours) = state.recording.fits_hours.filter(|hours| *hours < FEW_HOURS) {
        let text = match hours {
            0 => "Na záznam ostáva menej než hodina, disk je skoro plný alebo chýba".into(),
            _ => format!("Na záznam ostáva miesto už len na {hours} h"),
        };
        alerts.push(Alert { code: AlertCode::DiskLow, source: None, text });
    }
    if faults.is_unkept {
        let text =
            "Na disk sa nedá zapisovať, po reštarte by streamer nepokračoval s tým, čo platí teraz".into();
        alerts.push(Alert { code: AlertCode::NotKept, source: None, text });
    }
    if faults.are_settings_lost {
        let text = "Nastavenia na disku sú poškodené, platia pôvodné. Skontroluj ich a ulož".into();
        alerts.push(Alert { code: AlertCode::SettingsLost, source: None, text });
    }
    alerts
}

/// What a source that somebody sees or is about to see does not have.
fn missing(state: &State, faults: Faults, source: SourceId, place: &str) -> Vec<Alert> {
    let is_dark = state.sources.iter().any(|it| it.id == source && it.signal != Signal::Ok);
    let is_silent = source == SourceId::Pro && faults.is_silent;
    let picture = is_dark.then_some((AlertCode::NoPicture, "obraz"));
    let sound = is_silent.then_some((AlertCode::NoSound, "zvuk"));
    let alert = |(code, what): (AlertCode, &str)| {
        let text = format!("{} nemá {what} ({place})", source.name());
        Alert { code, source: Some(source), text }
    };
    [picture, sound].into_iter().flatten().map(alert).collect()
}
