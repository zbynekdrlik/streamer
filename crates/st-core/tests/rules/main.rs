//! The rules of `docs/API.md`, one test for each.

mod alerts;
mod broadcast;
mod cuts;
mod minute;
mod people;
mod recording;
mod restart;
mod settings;

use st_api::{
    Command, OnArgs, PreviewArgs, ProgramArgs, Settings, Signal, SourceId, State, Switch, TakeArgs,
    TransitionKind,
};
use st_core::{Done, News, Now, Refused, Setup, Streamer, Wanted};

/// The page and the Stream Deck are people, everybody else is a tool.
pub(crate) const DECK: &str = "companion";
pub(crate) const PAGE: &str = "page";
pub(crate) const TOOL: &str = "dcontroller";

/// A streamer with all its pictures, PRE on the air and PRO in the preview, and a clock that the test moves.
pub(crate) struct Bench {
    pub(crate) streamer: Streamer,
    pub(crate) now: Now,
}

impl Bench {
    pub(crate) fn new() -> Self {
        Self::with(Wanted { preview: SourceId::Pro, ..Wanted::default() })
    }

    pub(crate) fn with(wanted: Wanted) -> Self {
        Self::at(wanted, 1_797_932_512_000)
    }

    pub(crate) fn at(wanted: Wanted, wall_ms: u64) -> Self {
        let now = Now { wall_ms, run_ms: 700 };
        let mut streamer = Streamer::new(setup(), wanted, now);
        for source in SourceId::ALL {
            streamer.hear(News::Signal(source, Signal::Ok), now);
        }
        streamer.hear(News::Sound(Signal::Ok), now);
        Self { streamer, now }
    }

    pub(crate) fn state(&self) -> &State {
        self.streamer.state()
    }

    /// Program and preview.
    pub(crate) fn both(&self) -> (SourceId, SourceId) {
        (self.state().program, self.state().preview)
    }

    pub(crate) fn wait(&mut self, ms: u64) -> &mut Self {
        self.now.wall_ms += ms;
        self.now.run_ms += ms;
        self.streamer.step(self.now);
        self
    }

    pub(crate) fn hear(&mut self, news: News) -> &mut Self {
        self.streamer.hear(news, self.now);
        self
    }

    /// The connection of the broadcast that runs.
    pub(crate) fn connected(&mut self, is_connected: bool) -> &mut Self {
        let run = self.streamer.wanted().broadcast.run;
        self.hear(News::Connected { run, is_connected })
    }

    /// The recorder of the recording that runs.
    pub(crate) fn recorded(&mut self, file: Option<&str>) -> &mut Self {
        let run = self.streamer.wanted().recording.run;
        self.hear(News::Recorded { run, file: file.map(Into::into) })
    }

    pub(crate) fn ask(&mut self, client: &str, command: &Command) -> Result<Done, Refused> {
        self.streamer.apply(command, client, self.now)
    }

    /// A person does this and it must work.
    pub(crate) fn deck(&mut self, command: &Command) -> &mut Self {
        self.ask(DECK, command).unwrap();
        self
    }
}

pub(crate) fn setup() -> Setup {
    Setup {
        version: "0.1.0".into(),
        box_name: "stream-snv".into(),
        settings: Settings { fade_ms: 2000, ..Settings::default() },
        people: vec![DECK.into(), PAGE.into()],
    }
}

pub(crate) fn preview(source: SourceId) -> Command {
    Command::Preview(PreviewArgs { source })
}

pub(crate) fn take(kind: TransitionKind) -> Command {
    Command::Take(TakeArgs { kind, duration_ms: None })
}

pub(crate) fn cut_to(source: SourceId) -> Command {
    Command::Program(ProgramArgs { source, kind: TransitionKind::Cut, duration_ms: None })
}

pub(crate) fn fade_to(source: SourceId) -> Command {
    Command::Program(ProgramArgs { source, kind: TransitionKind::Fade, duration_ms: None })
}

pub(crate) fn broadcast(on: bool) -> Command {
    Command::Broadcast(OnArgs { on: Switch::Set(on) })
}

pub(crate) fn record(on: bool) -> Command {
    Command::Recording(OnArgs { on: Switch::Set(on) })
}
