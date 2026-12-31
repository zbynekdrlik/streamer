//! The figures under the keys, as on the control screen of vswitcher: how long a picture takes, how it is encoded, what comes
//! from the strih, what goes out, and how the computer is.

use st_api::{Inputs, Outputs, Second};

use crate::control::Mood;
use crate::state::{At, Fact, SLOT_MS, kbit, unseen};
use crate::words;

/// The names of the lines are short here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub mood: Mood,
    pub name: &'static str,
    pub says: String,
    /// It is from before the connection was lost.
    pub is_old: bool,
}

/// The lines of `facts` with these names, under a shorter one. `more` is said beside it where that is asked for.
fn lines<const N: usize>(facts: &[Fact], names: [(&str, &'static str, bool); N]) -> Vec<Line> {
    let line = |(name, short, has_more): (&str, _, bool)| {
        let fact = facts.iter().find(|fact| fact.name == name)?;
        let more = Some(&fact.more).filter(|more| has_more && !more.is_empty());
        let says = more.map_or_else(|| fact.says.clone(), |more| format!("{}, {more}", fact.says));
        Some(Line { mood: fact.mood, name: short, says, is_old: fact.is_old })
    };
    names.into_iter().filter_map(line).collect()
}

/// `arrives` are those under Stav.
pub fn comes(arrives: &[Fact], inputs: Option<&Inputs>) -> Vec<Line> {
    let picture = inputs.and_then(|it| it.picture.as_ref());
    let mut all = lines(
        arrives,
        [
            ("Obraz zo strihu", "Obraz", false),
            ("Kvalita obrazu zo strihu", "Kvalita", false),
            ("Zvuk", "Zvuk", false),
        ],
    );
    // The state may not be there yet, and then there are no others.
    if let Some((lost, first)) = picture.and_then(unseen).zip(all.first()) {
        let is_old = first.is_old;
        // Those of the morning are over.
        let mood = if is_old { Mood::Off } else { Mood::Good };
        all.insert(1, Line { mood, name: "Stratené obrazy", says: lost.to_string(), is_old });
    }
    all
}

pub fn goes(departs: &[Fact]) -> Vec<Line> {
    let names = [
        ("Vysielanie", "Vysielanie", false),
        ("Záznam", "Záznam", false),
        ("NDI", "NDI", false),
        ("Zvuk späť do mixu", "Zvuk do mixu", false),
    ];
    lines(departs, names)
}

pub fn computer(computer: &[Fact]) -> Vec<Line> {
    let names = [
        ("Hodiny", "Hodiny", false),
        ("Grafická karta", "Karta", true),
        ("Procesor", "Procesor", true),
        ("Disk na záznam", "Disk", false),
    ];
    lines(computer, names)
}

/// How one second was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Calm,
    Near,
    Bad,
}

impl Tone {
    /// The class in the style sheet.
    pub fn class(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Near => "near",
            Self::Bad => "bad",
        }
    }
}

/// A number and how it was in each second of the last minute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    pub tone: Tone,
    pub value: String,
    pub unit: &'static str,
    /// What it may be at most.
    pub limit: String,
    /// The bars of each tone, as a path in a field of [`WIDE`] and [`HIGH`].
    pub bars: Vec<(Tone, String)>,
    pub foot: String,
    /// The foot says something bad.
    pub is_bad: bool,
}

pub const WIDE: u32 = 240;
pub const HIGH: u32 = 100;
/// Where the line of the limit is, from above. There is room over it.
pub const LIMIT: u32 = 24;
const SECONDS: usize = 60;

/// A picture that took so long is near the limit, as in vswitcher.
const NEAR_MS: u32 = 25;

/// `shares` are parts of the limit. The newest one is at the right edge.
fn bars(shares: &[(f64, Tone)]) -> Vec<(Tone, String)> {
    let shares = &shares[shares.len().saturating_sub(SECONDS)..];
    let from = SECONDS - shares.len();
    let each = WIDE as usize / SECONDS;
    let bar = |(n, (share, _)): (usize, &(f64, Tone))| {
        let high = (share * f64::from(HIGH - LIMIT)).clamp(1.0, HIGH.into()).round();
        format!("M{} {HIGH}v-{high}h{}v{high}z", (from + n) * each, each - 1)
    };
    let of = |tone| {
        let path: String = shares.iter().enumerate().filter(|(_, it)| it.1 == tone).map(bar).collect();
        (!path.is_empty()).then_some((tone, path))
    };
    [Tone::Calm, Tone::Near, Tone::Bad].into_iter().filter_map(of).collect()
}

/// How long it takes until a picture is made. None while nobody knows it.
pub fn time(outputs: Option<&Outputs>, at: At<'_>) -> Option<Graph> {
    let outputs = outputs.filter(|it| !it.seconds.is_empty())?;
    let share = |second: &Second| f64::from(second.longest_ms) / f64::from(SLOT_MS);
    let tone = |second: &Second| match second.left_out {
        0 if second.longest_ms < NEAR_MS => Tone::Calm,
        0 => Tone::Near,
        _ => Tone::Bad,
    };
    let last = outputs.seconds.last()?;
    let pictures = outputs.pictures;
    let foot = match (pictures.left_out, pictures.left_out_at_ms) {
        (0, _) => format!("Od {} nechýba ani jeden obraz", at(outputs.since_ms)),
        (lost, None) => words::upper(&words::missed(lost)),
        (lost, Some(last)) => {
            format!("{}, naposledy {}", words::upper(&words::missed(lost)), words::on(&at(last)))
        }
    };
    Some(Graph {
        tone: tone(last),
        value: last.longest_ms.to_string(),
        unit: "ms",
        limit: format!("z {SLOT_MS} ms"),
        bars: bars(&outputs.seconds.iter().map(|it| (share(it), tone(it))).collect::<Vec<_>>()),
        foot,
        is_bad: outputs.seconds.iter().any(|it| it.left_out > 0),
    })
}

/// How many bits the pictures have, and in what they are encoded.
pub fn encoding(outputs: Option<&Outputs>) -> Option<Graph> {
    let outputs = outputs?;
    let it = &outputs.encoding.as_ref()?.picture;
    let now = words::rate(kbit(&outputs.seconds)?);
    let share = |second: &Second| (f64::from(second.kbit) / f64::from(it.kbit.max(1)), Tone::Calm);
    Some(Graph {
        tone: Tone::Calm,
        value: now.strip_suffix(" Mbit/s").unwrap_or(&now).into(),
        unit: "Mbit/s",
        limit: format!("najviac {}", words::rate(it.kbit.into())),
        bars: bars(&outputs.seconds.iter().map(share).collect::<Vec<_>>()),
        foot: format!("{} × {}, {} obr./s, {}", it.width, it.height, it.per_second, it.codec),
        is_bad: false,
    })
}
