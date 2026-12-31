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

    /// Which picture is as large as the screen after a press of the key in the corner of this one.
    pub fn grown(self, large: Option<Self>) -> Option<Self> {
        (large != Some(self)).then_some(self)
    }

    /// Its name within a line.
    pub fn within(self) -> &'static str {
        match self {
            Self::Preview => "náhľad",
            Self::Program => "program",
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

pub(crate) fn signal(state: &State, source: SourceId) -> Signal {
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

/// Nobody has seen yet what changed less than this time ago, and answers it with a press.
const UNSEEN_MS: u64 = 500;

/// What the keys of a change are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    program: SourceId,
    preview: SourceId,
    is_fading: bool,
}

impl Shown {
    pub fn of(state: &State) -> Self {
        Self { program: state.program, preview: state.preview, is_fading: fade(state).is_some() }
    }
}

/// What a person does at the keys. Each press means what this person saw, and not what came while the finger was on its
/// way: the own change at a double click, or that of somebody else. The times are of a clock that never goes back, in
/// ms.
#[derive(Clone, Debug, Default)]
pub struct Hand {
    shown: Option<Shown>,
    /// The source that was chosen last, until the answer is there.
    chosen: Option<SourceId>,
    /// How many times something was chosen.
    turn: u32,
    /// What a change was about before the preview became another one, and when it did. The newest is the last one.
    before: Vec<(SourceId, u64)>,
    /// When the last fade ended.
    ended_ms: Option<u64>,
    /// When somebody has chosen what goes out next, here or elsewhere. None once it has gone out.
    ready_ms: Option<u64>,
    /// When that was somebody else, and nothing was chosen before it.
    opened_ms: Option<u64>,
}

impl Hand {
    /// A key puts its picture into the preview only. What goes out stays until somebody cuts.
    ///
    /// It is asked for also when this page shows it there: the server may be further already, and otherwise it changes
    /// nothing. The number is for [`Hand::is_heard`].
    pub fn choose(&mut self, source: SourceId, now_ms: u64) -> (Command, u32) {
        self.turn = self.turn.wrapping_add(1);
        (self.chosen, self.ended_ms) = (Some(source), None);
        (self.ready_ms, self.opened_ms) = (Some(now_ms), None);
        (Command::Preview(PreviewArgs { source }), self.turn)
    }

    /// The answer to this choice is here, and `shown` is what came of it. Without a connection, or for a source that is
    /// on the air already, nothing did, and then nothing is chosen.
    pub fn is_heard(&mut self, turn: u32, shown: Shown, now_ms: u64) {
        self.sees(shown, now_ms);
        if turn == self.turn {
            self.ready_ms = self.ready_ms.filter(|_| self.chosen == Some(shown.preview));
            self.before = self.chosen.take().map(|chosen| (chosen, now_ms)).into_iter().collect();
        }
    }

    /// The page shows this from now on.
    pub fn sees(&mut self, shown: Shown, now_ms: u64) {
        let was = self.shown.replace(shown).unwrap_or(shown);
        if was.preview != shown.preview {
            self.before.retain(|&(_, at)| is_unseen(at, now_ms));
            self.before.push((was.preview, now_ms));
        }
        if was.program != shown.program {
            // What this person has chosen since is for the next change.
            let is_next = self.chosen.is_some_and(|chosen| chosen != shown.program);
            self.ready_ms = self.ready_ms.filter(|_| is_next);
        } else if was.preview != shown.preview {
            if !self.is_ready(now_ms) {
                self.opened_ms = Some(now_ms);
            }
            self.ready_ms = Some(now_ms);
        }
        if was.is_fading && !shown.is_fading {
            self.ended_ms = Some(now_ms);
        }
    }

    /// Whether Fade and Cut do anything. For hours nobody wants to change what goes out, and there is always something in
    /// the preview. So each change has to be chosen first, and a stray press does nothing. What was chosen long ago, as
    /// POST at the beginning of a service, is chosen once more.
    pub fn is_ready(&self, now_ms: u64) -> bool {
        self.ready_ms.is_some_and(|at| now_ms.saturating_sub(at) < READY_MS)
    }

    /// A press of one of these two. In the place of a command there can be the words for whoever pressed it in vain.
    pub fn press(
        &mut self,
        shown: Shown,
        kind: TransitionKind,
        now_ms: u64,
    ) -> Result<Option<Command>, &'static str> {
        match self.change(shown, kind, now_ms) {
            // Cut ends the fade, and that was chosen.
            command if shown.is_fading => Ok(command),
            Some(_) if !self.is_ready(now_ms) => Err(words::CHOOSE_FIRST),
            // It was meant for keys that did nothing, and what they would do now nobody has seen yet.
            Some(_) if self.opened_ms.is_some_and(|at| is_unseen(at, now_ms)) => Ok(None),
            command => Ok(command),
        }
    }

    /// What the two keys of a change ask for: a source by its name. [`Command::Take`] would exchange the two, whatever
    /// they are when it comes. None when it is on the air already, as after a double click: to ask for it again could
    /// only undo what somebody has changed since.
    pub fn change(&mut self, shown: Shown, kind: TransitionKind, now_ms: u64) -> Option<Command> {
        self.sees(shown, now_ms);
        let ended = self.ended_ms.is_some_and(|at| is_unseen(at, now_ms));
        // During a fade the other key does nothing, so only this one can have been meant for it.
        let ends_fade = kind == TransitionKind::Cut && (shown.is_fading || ended);
        let source = if ends_fade { shown.program } else { self.next(shown, now_ms) };
        // A choice without an answer is newer than what the page shows.
        let is_needed = shown.is_fading || source != shown.program || self.chosen == Some(source);
        is_needed.then_some(Command::Program(ProgramArgs { source, kind, duration_ms: None }))
    }

    /// The source that goes out next, as far as this person knows.
    fn next(&self, shown: Shown, now_ms: u64) -> SourceId {
        let before = self.before.iter().find(|&&(_, at)| is_unseen(at, now_ms));
        self.chosen.or(before.map(|it| it.0)).unwrap_or(shown.preview)
    }
}

/// So long a choice counts. It is enough to wait for the last words of a service.
const READY_MS: u64 = 5 * 60 * 1000;

/// What Fade and Cut would do now.
pub fn next(state: &State, is_ready: bool) -> String {
    match is_ready {
        _ if fade(state).is_some() => "Fade ide, Cut ho ukončí".into(),
        true => format!("Do programu pôjde {}", name(state, state.preview)),
        false => words::CHOOSE_FIRST.into(),
    }
}

fn is_unseen(at_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(at_ms) < UNSEEN_MS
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    /// It is not wanted, or nobody knows.
    #[default]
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
