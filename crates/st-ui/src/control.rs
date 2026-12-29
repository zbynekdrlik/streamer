//! What the page shows of the state, and what its keys ask for.

use st_api::{
    Command, OnAir, OnArgs, PreviewArgs, ProgramArgs, Recording, Signal, SourceId, State, Switch,
    TransitionKind, Writing,
};

use crate::words;

/// The two pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Preview,
    Program,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Self::Preview => "Náhľad",
            Self::Program => "Program",
        }
    }

    pub fn source(self, state: &State) -> SourceId {
        match self {
            Self::Preview => state.preview,
            Self::Program => state.program,
        }
    }

    /// Where a source is.
    fn of(state: &State, source: SourceId) -> Option<Self> {
        [Self::Program, Self::Preview].into_iter().find(|side| side.source(state) == source)
    }
}

/// What one of the two pictures shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Film {
    pub name: String,
    /// Why nothing moves in it.
    pub trouble: Option<&'static str>,
}

pub fn film(state: &State, side: Side) -> Film {
    let source = side.source(state);
    let trouble = match (signal(state, source), source) {
        (Signal::Ok | Signal::Unknown, _) => None,
        (Signal::Late, _) => Some("Obraz mešká"),
        (Signal::Lost, _) if side == Side::Program => Some("Obraz neprichádza, stojí posledný"),
        (Signal::Lost | Signal::Off, SourceId::Pro) => Some("Obraz zo strihu neprichádza"),
        (Signal::Lost | Signal::Off, _) => Some("Bez obrazu"),
    };
    Film { name: name(state, source), trouble }
}

fn signal(state: &State, source: SourceId) -> Signal {
    state.sources.iter().find(|it| it.id == source).map_or(Signal::Unknown, |it| it.signal)
}

fn name(state: &State, source: SourceId) -> String {
    let known = state.sources.iter().find(|it| it.id == source);
    known.map_or_else(|| source.name().into(), |it| it.name.clone())
}

/// The key of a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub source: SourceId,
    pub name: String,
    pub side: Option<Side>,
    pub note: &'static str,
}

/// The pictures of a service. TEST is for tests of the rig, so it has a key only while it is somewhere.
pub fn keys(state: &State) -> Vec<Key> {
    let is_shown = |source: &SourceId| match source {
        SourceId::Pre | SourceId::Pro | SourceId::Post => true,
        SourceId::Test | SourceId::Unknown => Side::of(state, *source).is_some(),
    };
    let key = |source: SourceId| {
        let side = Side::of(state, source);
        let note = match (side, signal(state, source), source) {
            (Some(Side::Program), ..) => "v programe",
            (Some(Side::Preview), ..) => "v náhľade",
            (None, Signal::Lost | Signal::Off, _) => "bez obrazu",
            (None, _, SourceId::Pre) => "pred začiatkom",
            (None, _, SourceId::Pro) => "strih",
            (None, _, SourceId::Post) => "po skončení",
            (None, ..) => "",
        };
        Key { source, name: name(state, source), side, note }
    };
    SourceId::ALL.into_iter().filter(is_shown).map(key).collect()
}

/// Two presses within this time are one: a double click, or a cut that was meant for the fade that just ended.
const ONE_PRESS_MS: u64 = 500;

/// What a person does at the keys, so that each press means what this person saw. The times are of any clock, in ms.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    /// The source that was chosen last, until the page has heard of it and shows it in the preview.
    chosen: Option<SourceId>,
    /// How many times something was chosen.
    turn: u32,
    /// Something was chosen after the last change.
    is_meant: bool,
    /// When what goes out changed the last time, and with which key. Without one the page only saw it.
    changed: Option<(u64, Option<TransitionKind>)>,
}

impl Hand {
    /// A key puts its picture into the preview only. What goes out stays until somebody cuts.
    ///
    /// It is asked for also when this page shows it there: the server may be further already, and otherwise it changes
    /// nothing. The number is for [`Hand::is_heard`].
    pub fn choose(&mut self, source: SourceId) -> (Command, u32) {
        self.turn = self.turn.wrapping_add(1);
        (self.chosen, self.is_meant) = (Some(source), true);
        (Command::Preview(PreviewArgs { source }), self.turn)
    }

    /// The answer to this choice is here, so the page shows what came of it.
    pub fn is_heard(&mut self, turn: u32) {
        if turn == self.turn {
            self.chosen = None;
        }
    }

    /// The page shows that another source goes out, or that a fade is over.
    pub fn sees_change(&mut self, now_ms: u64) {
        self.changed = Some((now_ms, None));
    }

    /// What the two keys of a change ask for: the source that was chosen or that the page shows in the preview, by its
    /// name. [`Command::Take`] would exchange the two, whatever they are when it comes. None for a press that belongs to
    /// the one before it.
    pub fn change(&mut self, state: &State, kind: TransitionKind, now_ms: u64) -> Option<Command> {
        let program = |source| Some(Command::Program(ProgramArgs { source, kind, duration_ms: None }));
        if kind == TransitionKind::Cut && fade(state).is_some() {
            // A cut to what goes out already ends the fade. Its second press must not bring what waits in the preview.
            (self.is_meant, self.changed) = (false, Some((now_ms, Some(kind))));
            return program(state.program);
        }
        let is_one = |(at, key): (u64, Option<TransitionKind>)| {
            now_ms.saturating_sub(at) < ONE_PRESS_MS && key.is_none_or(|key| key == kind)
        };
        if !self.is_meant && self.changed.is_some_and(is_one) {
            return None;
        }
        (self.is_meant, self.changed) = (false, Some((now_ms, Some(kind))));
        program(self.chosen.unwrap_or(state.preview))
    }
}

/// The fade that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fade {
    pub duration_ms: u32,
    pub began_ms: u64,
}

/// How far the clock of the page is from that of the server is known only to about half a second.
const UNSURE_MS: u64 = 1000;

impl Fade {
    /// How much of it is over, for a page that came during it. One that saw it begin shows it from its beginning.
    pub fn gone_ms(self, now_ms: u64) -> u64 {
        let gone = now_ms.saturating_sub(self.began_ms).min(self.duration_ms.into());
        if gone < UNSURE_MS { 0 } else { gone }
    }
}

pub fn fade(state: &State) -> Option<Fade> {
    let it = state.transition;
    let runs = it.active && it.kind == TransitionKind::Fade;
    let began_ms = it.began_ms.unwrap_or(state.at_ms);
    runs.then_some(Fade { duration_ms: it.duration_ms, began_ms })
}

/// How well something goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// It is not wanted.
    Off,
    Good,
    Bad,
}

impl Mood {
    /// Its class in the style sheet.
    pub fn class(self) -> &'static str {
        match self {
            Self::Off => "dot none",
            Self::Good => "dot",
            Self::Bad => "dot bad",
        }
    }
}

/// The broadcast or the recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub mood: Mood,
    pub says: String,
    pub is_on: bool,
    /// Since when, in ms since 1970.
    pub since_ms: Option<u64>,
}

pub fn broadcast(state: &State) -> Row {
    let it = &state.broadcast;
    let (mood, says) = match it.state {
        _ if !it.on => (Mood::Off, "nevysiela sa"),
        OnAir::Live => (Mood::Good, "ide von"),
        OnAir::Retrying => (Mood::Bad, "výpadok, spája sa znova"),
        OnAir::Off | OnAir::Connecting | OnAir::Unknown => (Mood::Bad, "spája sa"),
    };
    Row { mood, says: says.into(), is_on: it.on, since_ms: it.since_ms.filter(|_| it.on) }
}

/// `now_ms` is by the clock of the server.
pub fn recording(it: &Recording, now_ms: u64) -> Row {
    let (mood, says) = match it.state {
        _ if !it.on => (Mood::Off, "nenahráva sa".into()),
        Writing::Failed => (Mood::Bad, "nedá sa zapísať, skúša sa znova".into()),
        Writing::Writing => {
            let ends = it.ends_at_ms.map(|end| words::ends_in(end.saturating_sub(now_ms)));
            (Mood::Good, ends.or_else(|| it.file.clone()).unwrap_or_default())
        }
        Writing::Off | Writing::Starting | Writing::Unknown => (Mood::Good, "začína sa".into()),
    };
    Row { mood, says, is_on: it.on, since_ms: it.since_ms.filter(|_| it.on) }
}

/// What is said of the broadcast at the top, and whether people see it.
pub fn on_air(state: &State) -> (&'static str, Mood) {
    match state.broadcast.state {
        _ if !state.broadcast.on => ("NEVYSIELA SA", Mood::Off),
        OnAir::Live => ("NAŽIVO", Mood::Good),
        OnAir::Retrying => ("VÝPADOK", Mood::Bad),
        OnAir::Off | OnAir::Connecting | OnAir::Unknown => ("SPÁJA SA", Mood::Bad),
    }
}

/// On or off, as somebody saw it when the key was pressed. So two people who press at once do not undo each other.
pub fn turned(row: &Row) -> OnArgs {
    OnArgs { on: Switch::Set(!row.is_on) }
}
