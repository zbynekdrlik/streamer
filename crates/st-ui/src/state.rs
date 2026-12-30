//! What is said under "Stav": what comes, what goes out, and how the computer and its programs are.

use std::cmp::Ordering;

use st_api::{
    AlertCode, Computer, Inputs, Load, OnAir, Outputs, Program, ProgramId, Runs, Signal, SourceId, State,
    Writing,
};

use crate::control::Mood;
use crate::words;

/// One line. What is empty is not shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fact {
    pub mood: Mood,
    pub name: &'static str,
    /// More about it, small under the name.
    pub about: String,
    pub says: String,
    /// Small under that.
    pub more: String,
    /// For whoever looks closer, in English.
    pub why: Option<String>,
}

impl Fact {
    fn new(mood: Mood, name: &'static str, says: impl Into<String>) -> Self {
        Self { mood, name, says: says.into(), ..Self::default() }
    }

    fn about(self, about: impl Into<String>) -> Self {
        Self { about: about.into(), ..self }
    }

    fn more(self, more: impl Into<String>) -> Self {
        Self { more: more.into(), ..self }
    }
}

/// What nobody could tell.
const UNKNOWN: &str = "nedá sa zistiť";

/// Says a time of the day, given in ms since 1970, as people here read it.
pub type At<'a> = &'a dyn Fn(u64) -> String;

/// Since when the picture of the strih is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outage {
    comes: Option<bool>,
    since_ms: Option<u64>,
}

impl Outage {
    /// The page has this state from now on. One that came during an outage does not know when that began.
    pub fn sees(&mut self, state: &State) {
        let comes = !is_missing(signal(state, SourceId::Pro));
        let was = self.comes.replace(comes);
        if comes {
            self.since_ms = None;
        } else if was == Some(true) {
            self.since_ms = Some(state.at_ms);
        }
    }

    /// How long it has lasted. `now_ms` is by the clock of the server.
    pub fn lasts_ms(self, now_ms: u64) -> Option<u64> {
        Some(now_ms.saturating_sub(self.since_ms?))
    }
}

fn is_missing(signal: Signal) -> bool {
    matches!(signal, Signal::Lost | Signal::Off)
}

fn signal(state: &State, source: SourceId) -> Signal {
    state.sources.iter().find(|it| it.id == source).map_or(Signal::Unknown, |it| it.signal)
}

fn comes(signal: Signal) -> (Mood, &'static str) {
    match signal {
        Signal::Ok => (Mood::Good, "ide"),
        Signal::Late => (Mood::Bad, "mešká"),
        Signal::Lost | Signal::Off => (Mood::Bad, "neprichádza"),
        Signal::Unknown => (Mood::Off, UNKNOWN),
    }
}

/// `missing_ms` is how long the picture of the strih has been missing, when the page knows it.
pub fn arrives(state: &State, inputs: Option<&Inputs>, missing_ms: Option<u64>) -> Vec<Fact> {
    let picture = inputs.and_then(|it| it.picture.as_ref());
    let sound = inputs.and_then(|it| it.sound.as_ref());
    let pro = signal(state, SourceId::Pro);
    let (mood, says) = comes(pro);
    let about = match picture {
        _ if is_missing(pro) && state.program == SourceId::Pro => {
            "v programe stojí posledný obraz, zvuk ide ďalej".into()
        }
        Some(it) => {
            let late = it.latency_ms.map(|late| format!("oneskorenie {}", words::seconds(late)));
            [Some(it.from.clone()), late].into_iter().flatten().collect::<Vec<_>>().join(", ")
        }
        None => String::new(),
    };
    let more = match picture.and_then(|it| it.lost) {
        _ if is_missing(pro) => missing_ms.map(|ms| format!("už {}", words::lasts(ms))).unwrap_or_default(),
        Some(0) => "nič sa nestratilo".into(),
        Some(lost) => words::missed(lost),
        None => String::new(),
    };
    let from_strih = Fact::new(mood, "Obraz zo strihu", says).about(about).more(more);

    let (mood, says) = comes(sound.map_or(Signal::Unknown, |it| it.signal));
    let says = if says == "mešká" { "vypadáva" } else { says };
    let more = match sound.map(|it| it.lost) {
        Some(0) => "nič sa nestratilo".into(),
        Some(samples) => format!("chýbalo {}", words::sound(samples)),
        None => String::new(),
    };
    let about = "z Dante, v programe spolu s obrazom";
    let heard = Fact::new(mood, "Zvuk", says).about(about).more(more);

    let page = |name, source| {
        let (mood, says) = comes(signal(state, source));
        Fact::new(mood, name, says)
    };
    vec![from_strih, heard, page("Stránka PRE", SourceId::Pre), page("Stránka POST", SourceId::Post)]
}

/// The last answers about what goes out, so that it is known how much of it goes in a second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// When each came, by a clock that never goes back, in ms.
    answers: Vec<(u64, Outputs)>,
}

/// A key picture has the bits of many others, and one comes at least every two seconds. So a rate is over a few of them.
const RATE_MS: u64 = 6000;

impl Sent {
    /// None is an answer that did not come.
    pub fn hears(&mut self, outputs: Option<Outputs>, now_ms: u64) {
        let Some(outputs) = outputs else { return self.answers.clear() };
        // Another count, after a new start of the engine.
        self.answers
            .retain(|(at, it)| it.since_ms == outputs.since_ms && now_ms.saturating_sub(*at) <= RATE_MS);
        self.answers.push((now_ms, outputs));
    }

    pub fn now(&self) -> Option<&Outputs> {
        self.answers.last().map(|(_, outputs)| outputs)
    }

    /// In kbit a second. None until there are two answers.
    fn rate(&self) -> Option<u64> {
        let ((from, first), (to, last)) = (self.answers.first()?, self.answers.last()?);
        let bits = 8 * last.broadcast.bytes.saturating_sub(first.broadcast.bytes);
        bits.checked_div(to - from)
    }
}

/// After so long a picture that was left out is no news any more.
const FORGIVEN_MS: u64 = 60_000;

/// `now_ms` is by the clock of the server.
pub fn departs(state: &State, sent: &Sent, now_ms: u64, at: At<'_>) -> Vec<Fact> {
    let outputs = sent.now();
    let since = |since: Option<u64>| since.map(|ms| format!("od {}", at(ms))).unwrap_or_default();

    let it = &state.broadcast;
    let (mood, says) = match it.state {
        _ if !it.on => (Mood::Off, "nevysiela sa".into()),
        OnAir::Live => (Mood::Good, sent.rate().map_or_else(|| "ide".into(), words::rate)),
        OnAir::Retrying => (Mood::Bad, "výpadok, spája sa znova".into()),
        OnAir::Off | OnAir::Connecting | OnAir::Unknown => (Mood::Bad, "spája sa".into()),
    };
    let size = outputs.map(|it| format!(", {} × {}", it.broadcast.width, it.broadcast.height));
    let left_out = outputs.map_or(0, |it| it.broadcast.left_out);
    let about = match left_out {
        0 => format!("do restreamera{}", size.unwrap_or_default()),
        left_out => format!("do restreamera {}", words::missed(left_out)),
    };
    let more = since(it.since_ms.filter(|_| it.on));
    let broadcast = Fact::new(mood, "Vysielanie", says).about(about).more(more);

    let it = &state.recording;
    let written = outputs.map(|it| it.recording);
    let (mood, says) = match it.state {
        _ if !it.on => (Mood::Off, "nenahráva sa".into()),
        Writing::Writing => {
            let size = written.and_then(|it| it.bytes);
            (Mood::Good, size.map_or_else(|| "zapisuje sa".into(), words::size))
        }
        Writing::Failed => (Mood::Bad, "nedá sa zapísať".into()),
        Writing::Off | Writing::Starting | Writing::Unknown => (Mood::Good, "začína sa".into()),
    };
    let about = match written.map_or(0, |it| it.left_out) {
        0 => it.file.clone().unwrap_or_default(),
        left_out => format!("v záznamoch {}", words::missed(left_out)),
    };
    let more = since(it.since_ms.filter(|_| it.on));
    let recording = Fact::new(mood, "Záznam", says).about(about).more(more);

    let ndi = match outputs.map(|it| it.ndi.as_ref()) {
        None => Fact::new(Mood::Off, "NDI", UNKNOWN),
        Some(None) => Fact::new(Mood::Bad, "NDI", "neodpovedá"),
        Some(Some(it)) if it.signal == Signal::Ok => {
            let more = match it.receivers {
                0 => "nikto si ho neberie".into(),
                n => format!("berie si ho {n}×"),
            };
            Fact::new(Mood::Good, "NDI", "ide").about(it.name.clone()).more(more)
        }
        Some(Some(it)) => {
            let fact = Fact::new(Mood::Bad, "NDI", "nejde").about(it.name.clone());
            Fact { why: it.error.clone(), ..fact }
        }
    };

    let pictures = match outputs.map(|it| it.pictures) {
        None => Fact::new(Mood::Off, "Obrazy načas", UNKNOWN),
        Some(it) if it.left_out == 0 => Fact::new(Mood::Good, "Obrazy načas", "všetky"),
        Some(it) => {
            let is_new = it.left_out_at_ms.is_some_and(|at| now_ms.saturating_sub(at) < FORGIVEN_MS);
            let mood = if is_new { Mood::Bad } else { Mood::Good };
            let last = it
                .left_out_at_ms
                .map(|last| format!("naposledy {}", words::on(&at(last))))
                .unwrap_or_default();
            Fact::new(mood, "Obrazy načas", words::missed(it.left_out)).more(last)
        }
    };
    vec![broadcast, recording, ndi, pictures.about("každú sekundu ich má byť 30")]
}

/// So long there is for a picture.
const SLOT_MS: u32 = 33;
/// From here on nothing is left for what comes suddenly.
const BUSY: u32 = 90;
const HOT: u32 = 90;

pub fn computer(state: &State, outputs: Option<&Outputs>, computer: Option<&Computer>) -> Vec<Fact> {
    let takes = outputs.and_then(|it| it.pictures.takes_ms).map(|takes| {
        let mood = if takes <= SLOT_MS { Mood::Good } else { Mood::Bad };
        let about = format!("najviac môže {SLOT_MS} ms");
        Fact::new(mood, "Obraz je hotový za", format!("{takes} ms")).about(about)
    });
    let load = |name, Load { percent, celsius }: Load| {
        let is_well = percent.is_none_or(|it| it < BUSY) && celsius.is_none_or(|it| it < HOT);
        let percent = percent.map(|it| format!("{it} %"));
        let celsius = celsius.map(|it| format!("{it} °C"));
        let mut both = [percent, celsius].into_iter().flatten();
        let fact = Fact::new(if is_well { Mood::Good } else { Mood::Bad }, name, both.next()?);
        Some(fact.more(both.next().unwrap_or_default()))
    };
    let free = outputs.and_then(|it| it.recording.free_bytes);
    let disk = state.recording.fits_hours.map(|hours| {
        let is_low = state.alerts.iter().any(|alert| alert.code == AlertCode::DiskLow);
        let hours = format!("ešte {hours} {}", words::plural(hours.into(), ["hodina", "hodiny", "hodín"]));
        let about = free.map(|free| format!("{} voľných", words::size(free))).unwrap_or_default();
        Fact::new(if is_low { Mood::Bad } else { Mood::Good }, "Disk na záznam", hours).about(about)
    });
    let processor = computer.and_then(|it| load("Procesor", it.processor));
    let card = computer.and_then(|it| load("Grafická karta", it.card));
    [takes, processor, card, disk].into_iter().flatten().collect()
}

pub fn programs(computer: Option<&Computer>, at: At<'_>) -> Vec<Fact> {
    let known = computer.map(|it| &it.programs[..]).unwrap_or_default();
    if known.is_empty() {
        return vec![Fact::new(Mood::Off, "Ako bežia", UNKNOWN)];
    }
    let of = |id| known.iter().find(|it| it.id == id);
    let one = |name, id| of(id).map(|it| program(name, it, at));
    let both = of(ProgramId::Out).zip(of(ProgramId::Ndi)).map(|(out, ndi)| pair(out, ndi, at));
    let engine = one("Obraz a vysielanie", ProgramId::Engine);
    let pages = one("Stránky PRE a POST", ProgramId::Pages);
    let view = one("Živý obraz na tejto stránke", ProgramId::View);
    [engine, both, pages, view].into_iter().flatten().collect()
}

/// Two on one line. When it is not the same with both, it is about the one that is worse.
fn pair(out: &Program, ndi: &Program, at: At<'_>) -> Fact {
    let name = "Záznam a NDI";
    let (since_ms, restarts) = (out.since_ms.max(ndi.since_ms), out.restarts + ndi.restarts);
    match rank(out).cmp(&rank(ndi)) {
        Ordering::Equal => program(name, &Program { since_ms, restarts, ..*out }, at),
        Ordering::Greater => program(name, out, at).about("len záznam"),
        Ordering::Less => program(name, ndi, at).about("len NDI"),
    }
}

/// How bad it is with one.
fn rank(program: &Program) -> u8 {
    match program.state {
        Runs::Runs => 0,
        Runs::Unknown => 1,
        Runs::Starts => 2,
        Runs::Fails => 3,
        Runs::Off => 4,
    }
}

fn program(name: &'static str, it: &Program, at: At<'_>) -> Fact {
    let (mood, says) = match it.state {
        Runs::Runs => (Mood::Good, "beží"),
        Runs::Starts => (Mood::Bad, "spúšťa sa"),
        Runs::Fails => (Mood::Bad, "padá, spúšťa sa znova"),
        Runs::Off => (Mood::Bad, "nebeží"),
        Runs::Unknown => (Mood::Off, UNKNOWN),
    };
    let since = it.since_ms.map(|since| format!("od {}", at(since)));
    let fell = (it.restarts > 0).then(|| format!("spadol {}×", it.restarts));
    let more: Vec<_> = [since, fell].into_iter().flatten().collect();
    Fact::new(mood, name, says).more(more.join(", "))
}
