//! What is said under "Stav": what comes, what goes out, and how the computer and its programs are.

use std::cmp::Ordering;

use st_api::{
    AlertCode, BackFrom, Computer, Inputs, Load, OnAir, OutputBack, Outputs, PictureInput, Program,
    ProgramId, Quality, Resends, Runs, Second, Settings, Signal, SourceId, State, Writing,
};

use crate::control::{Mood, signal};
use crate::settings::short;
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
    /// It was so. Nobody knows whether it still is.
    pub is_old: bool,
    /// It is bad, and the bar does not have to say it: there is an alert for it, or it is over.
    pub is_told: bool,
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

    fn told(self, is_told: bool) -> Self {
        Self { is_told, ..self }
    }

    /// Something is wrong of which the bar says nothing yet.
    pub fn is_news(&self) -> bool {
        self.mood == Mood::Bad && !self.is_told
    }
}

fn has_alert(state: &State, code: AlertCode, source: Option<SourceId>) -> bool {
    state.alerts.iter().any(|alert| alert.code == code && alert.source == source)
}

/// They are from before the connection was lost or the device slept.
pub fn old(facts: Vec<Fact>) -> Vec<Fact> {
    facts.into_iter().map(|fact| Fact { mood: Mood::Off, is_old: true, ..fact }).collect()
}

/// Whether something is wrong for which there is no alert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Health {
    /// Something does not answer, so nobody may call it well.
    #[default]
    Unknown,
    Well,
    /// Since then, by a clock that never goes back, in ms. At the beginning of a broadcast it is so for a moment too.
    Ill(u64),
    /// It lasts.
    Bad,
}

/// After this it does not go away by itself.
const LASTS_MS: u64 = 5000;

impl Health {
    /// `is_bad` is none while something does not answer and the rest is well.
    pub fn sees(self, is_bad: Option<bool>, now_ms: u64) -> Self {
        match (self, is_bad) {
            (_, Some(false)) => Self::Well,
            // What was wrong did not go away by that.
            (Self::Ill(_) | Self::Bad, None) => self,
            (Self::Well | Self::Unknown, None) => Self::Unknown,
            (Self::Well | Self::Unknown, Some(true)) => Self::Ill(now_ms),
            (Self::Ill(since), Some(true)) if now_ms.saturating_sub(since) < LASTS_MS => self,
            (Self::Ill(_) | Self::Bad, Some(true)) => Self::Bad,
        }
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
    /// The page has this state from now on, or none while it has no connection. One that comes during an outage does not
    /// know when that began.
    pub fn sees(&mut self, state: Option<&State>) {
        let Some(state) = state else { return *self = Self::default() };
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

fn comes(signal: Signal) -> (Mood, &'static str) {
    match signal {
        Signal::Ok => (Mood::Good, "ide"),
        Signal::Late => (Mood::Bad, "mešká"),
        Signal::Lost | Signal::Off => (Mood::Bad, "neprichádza"),
        Signal::Unknown => (Mood::Off, UNKNOWN),
    }
}

/// How many pictures of the strih were not seen. For whoever watches it is the same whether one never came or came too
/// late.
pub fn unseen(it: &PictureInput) -> Option<u64> {
    Some(it.lost? + it.surplus.map_or(0, |much| it.dropped.saturating_sub(much)))
}

/// `missing_ms` is how long the picture of the strih has been missing, when the page knows it.
pub fn arrives(state: &State, inputs: Option<&Inputs>, missing_ms: Option<u64>) -> Vec<Fact> {
    let picture = inputs.and_then(|it| it.picture.as_ref());
    let sound = inputs.and_then(|it| it.sound.as_ref());
    let pro = signal(state, SourceId::Pro);
    // The strih works, but has nothing to send.
    let is_black = !is_missing(pro) && picture.is_some_and(|it| it.has_signal == Some(false));
    let (mood, says) = if is_black { (Mood::Bad, "je čierny") } else { comes(pro) };
    let about = match picture {
        _ if is_missing(pro) && state.program == SourceId::Pro => {
            let picture = if pro == Signal::Lost { "stojí posledný obraz" } else { "je čierny obraz" };
            let is_heard = sound.is_some_and(|it| it.signal == Signal::Ok);
            format!("v programe {picture}{}", if is_heard { ", zvuk ide ďalej" } else { "" })
        }
        Some(it) if is_black => format!("{} nemá obraz", it.from),
        Some(it) => {
            let late = it.latency_ms.map(|late| format!("oneskorenie {}", words::seconds(late)));
            [Some(it.from.clone()), late].into_iter().flatten().collect::<Vec<_>>().join(", ")
        }
        None => String::new(),
    };
    let more = match picture.and_then(unseen) {
        _ if is_missing(pro) => missing_ms.map(|ms| format!("už {}", words::lasts(ms))).unwrap_or_default(),
        Some(0) => "nič sa nestratilo".into(),
        Some(lost) => words::missed(lost),
        None => String::new(),
    };
    let no_picture = |source| has_alert(state, AlertCode::NoPicture, Some(source));
    let is_told = !is_black && no_picture(SourceId::Pro);
    let from_strih = Fact::new(mood, "Obraz zo strihu", says).about(about).more(more).told(is_told);

    let (mood, says) = comes(sound.map_or(Signal::Unknown, |it| it.signal));
    // Sound that is not there in its time is silence, and it is not among the lost one.
    let says = if says == "mešká" { "vypadáva" } else { says };
    let more = match sound {
        Some(it) if it.signal == Signal::Late => "prichádza neskoro".into(),
        Some(it) if it.lost > 0 || it.underruns > 0 => {
            let lost = (it.lost > 0).then(|| format!("chýbalo {}", words::sound(it.lost)));
            let gaps = (it.underruns > 0).then(|| words::gaps(it.underruns));
            [lost, gaps].into_iter().flatten().collect::<Vec<_>>().join(", ")
        }
        Some(it) if it.signal == Signal::Ok => "nič sa nestratilo".into(),
        _ => String::new(),
    };
    let about = "z Dante, v programe spolu s obrazom";
    let is_told = has_alert(state, AlertCode::NoSound, Some(SourceId::Pro));
    let heard = Fact::new(mood, "Zvuk", says).about(about).more(more).told(is_told);

    let page = |name, source, address: fn(&Settings) -> &String| {
        let address = state.settings.as_ref().map(|it| short(address(it)));
        // Somebody wanted none, and that is no trouble.
        let (mood, says) = match address {
            Some("") => (Mood::Off, "bez adresy"),
            _ => comes(signal(state, source)),
        };
        Fact::new(mood, name, says).about(address.unwrap_or_default()).told(no_picture(source))
    };
    let pre = page("Stránka PRE", SourceId::Pre, |it| &it.pre);
    let post = page("Stránka POST", SourceId::Post, |it| &it.post);
    let of_way =
        [picture.and_then(|it| it.quality).map(quality), picture.and_then(|it| it.resends).map(resent)];
    [Some(from_strih), Some(heard), Some(pre), Some(post)].into_iter().chain(of_way).flatten().collect()
}

/// The strih sends fewer bits as soon as something is lost on the way, so this says how good the way is.
fn quality(it: Quality) -> Fact {
    let is_lower = it.bits_per_pixel < Quality::HIGHEST;
    let bits = it.bits_per_pixel;
    let says =
        format!("{bits} {}", words::plural(bits.into(), ["bit na bod", "bity na bod", "bitov na bod"]));
    let more = match it.lowest_in_hour < bits {
        true => format!("za hodinu najmenej {}", it.lowest_in_hour),
        false => String::new(),
    };
    // The picture comes whole all the same.
    Fact::new(if is_lower { Mood::Bad } else { Mood::Good }, "Kvalita obrazu zo strihu", says)
        .about(format!("JPEG XS, najlepšia je {}", Quality::HIGHEST))
        .more(more)
        .told(true)
}

/// What was lost on the way and came again in time, so that nobody has seen it.
fn resent(it: Resends) -> Fact {
    let asked = it.asked + it.asked_slices;
    let more = match (asked, it.too_late) {
        (0, _) => String::new(),
        (_, 0) => "všetko prišlo včas".into(),
        (_, late) => format!("neskoro prišlo {late}"),
    };
    let says = if asked == 0 { "nič".into() } else { words::parts(asked) };
    Fact::new(Mood::Good, "Poslané znova", says).about("čo sa po ceste stratilo").more(more)
}

/// The last answers about what goes out, so that it is known how much of it goes in a second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// When each came, by a clock that never goes back, in ms.
    answers: Vec<(u64, Outputs)>,
    has_paused: bool,
}

/// A key picture has the bits of many others, and one comes at least every two seconds. So a rate is over a few of them.
const RATE_MS: u64 = 6000;

impl Sent {
    /// Nobody looks at the page. While its device sleeps, that clock can stand still.
    pub fn pauses(&mut self) {
        self.has_paused = true;
    }

    /// None is an answer that did not come.
    pub fn hears(&mut self, outputs: Option<Outputs>, now_ms: u64) {
        let has_paused = std::mem::take(&mut self.has_paused);
        let Some(outputs) = outputs else { return self.answers.clear() };
        // Nothing went out since the last one. The time before a broadcast or in an outage does not belong to its rate.
        let has_stood = self.now().is_some_and(|it| it.broadcast.bytes == outputs.broadcast.bytes);
        // With another time the engine was started anew and counts from 0.
        self.answers.retain(|(at, it)| {
            let is_same = it.since_ms == outputs.since_ms && !has_paused && !has_stood;
            is_same && now_ms.saturating_sub(*at) <= RATE_MS
        });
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
    // It is the time at which somebody began it, and not that of an outage.
    let since = |since: Option<u64>, mood, is_on: &str| match since.map(at) {
        Some(at) if mood == Mood::Bad => format!("{is_on} od {at}"),
        Some(at) => format!("od {at}"),
        None => String::new(),
    };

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
        left_out => format!("restreameru {}", words::missed(left_out)),
    };
    let more = since(it.since_ms.filter(|_| it.on), mood, "zapnuté");
    let is_told = has_alert(state, AlertCode::BroadcastDown, None);
    let broadcast = Fact::new(mood, "Vysielanie", says).about(about).more(more).told(is_told);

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
    let more = since(it.since_ms.filter(|_| it.on), mood, "zapnutý");
    let is_told = has_alert(state, AlertCode::RecordingFailed, None);
    let recording = Fact::new(mood, "Záznam", says).about(about).more(more).told(is_told);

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
        // Why is in the log, in the words of the library.
        Some(Some(it)) => Fact::new(Mood::Bad, "NDI", "nejde").about(it.name.clone()),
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
            // Once is over, and nobody has to do anything. For again and again there is an alert.
            Fact::new(mood, "Obrazy načas", words::missed(it.left_out)).more(last).told(true)
        }
    };
    let pictures = pictures.about("každú sekundu ich má byť 30");
    let way = outputs.map(|it| {
        let more = match it.broadcast.outages {
            0 => "bez výpadku".into(),
            outages => words::gaps(outages.into()),
        };
        let is_live = state.broadcast.state == OnAir::Live;
        let (mood, says) = match it.broadcast.waits_ms {
            _ if !state.broadcast.on => (Mood::Off, "nevysiela sa".into()),
            _ if !is_live => (Mood::Bad, "nie je".into()),
            0..WAITS_MS => (Mood::Good, "stíha".into()),
            waits => (Mood::Bad, format!("mešká {}", words::seconds(waits))),
        };
        // That there is none the first line says too.
        let fact = Fact::new(mood, "Spojenie s restreamerom", says);
        fact.about("či všetko odíde hneď").more(more).told(!is_live)
    });
    let output = outputs.map(|it| output(state, it.back.as_ref(), now_ms, at));
    let all = [Some(broadcast), Some(recording), Some(ndi), Some(pictures), way, output];
    all.into_iter().flatten().collect()
}

/// What the viewers get, which streamer takes back and plays.
fn output(state: &State, back: Option<&OutputBack>, now_ms: u64, at: At<'_>) -> Fact {
    let fact = |mood, says: String| Fact::new(mood, "Výstup", says);
    let Some(it) = back else { return fact(Mood::Bad, "kontrola neodpovedá".into()) };
    let about = match it.from {
        Some(BackFrom::Engine) => "priamo z kódovania, nevysiela sa",
        _ => "ako ho dostáva divák, späť z restreamera",
    };
    if it.from.is_none() {
        // In an outage nothing can come back.
        let is_told = has_alert(state, AlertCode::BroadcastDown, None);
        return fact(Mood::Bad, "nevracia sa".into()).about(about).told(is_told);
    }
    let is_new = |at: Option<u64>| at.is_some_and(|last| now_ms.saturating_sub(last) < FORGIVEN_MS);
    let has_looked = !is_new(it.unseen_at_ms);
    let mood = match is_new(it.fault_at_ms) {
        true => Mood::Bad,
        false if has_looked => Mood::Good,
        false => Mood::Off,
    };
    let last = it.fault_at_ms.filter(|_| it.faults() > 0);
    let last = last.map(|last| format!("naposledy {}", words::on(&at(last))));
    let unseen = (it.unseen > 0).then(|| words::unseen(it.unseen));
    let more: Vec<_> = words::faults(it).into_iter().chain(last).chain(unseen).collect();
    // As with a picture that was left out: once is over, and it is seen in the picture itself.
    fact(mood, words::output(it, has_looked)).about(about).more(more.join(", ")).told(true)
}

/// When more than this waits to be sent, the way is too slow. At 2 s pictures are left out.
const WAITS_MS: u32 = 500;

/// So many kbit a second the pictures have now, whether they are broadcast or not.
pub fn kbit(seconds: &[Second]) -> Option<u64> {
    let last = &seconds[seconds.len().saturating_sub((RATE_MS / 1000) as usize)..];
    let all: u64 = last.iter().map(|second| u64::from(second.kbit)).sum();
    all.checked_div(last.len() as u64)
}

/// In what the broadcast and the recording are encoded.
pub fn encoding(outputs: Option<&Outputs>) -> Vec<Fact> {
    let Some((outputs, it)) = outputs.and_then(|outputs| Some((outputs, outputs.encoding.as_ref()?))) else {
        return vec![Fact::new(Mood::Off, "Obraz", UNKNOWN)];
    };
    let picture = &it.picture;
    let size = format!("{} × {}", picture.width, picture.height);
    let rate = kbit(&outputs.seconds).map_or_else(|| UNKNOWN.into(), words::rate);
    let sound = &it.sound;
    let channels = match sound.channels {
        1 => "mono".into(),
        2 => "stereo".into(),
        many => format!("{many} kanálov"),
    };
    let fact = |name, says: String| Fact::new(Mood::Good, name, says);
    vec![
        fact("Obraz", size)
            .about(format!("{}, kóduje {}", picture.codec, picture.by))
            .more(format!("{} obrazov za sekundu", picture.per_second)),
        fact("Dátový tok obrazu", rate)
            .about("pokojný obraz potrebuje menej")
            .more(format!("najviac {}", words::rate(picture.kbit.into()))),
        fact("Kľúčový obraz", format!("každé {}", words::seconds(picture.key_ms)))
            .about("od neho sa pripojí nový divák"),
        fact("Zvuk", format!("{} kbit/s", sound.kbit))
            .about(sound.codec.clone())
            .more(format!("{} kHz, {channels}", sound.hz / 1000)),
    ]
}

/// So long there is for a picture.
pub const SLOT_MS: u32 = 33;
/// From here on nothing is left for what comes suddenly.
const BUSY: u32 = 90;
const HOT: u32 = 90;

/// `state` and `outputs` are old ones when `is_old`. How busy the computer is does not come from the engine.
pub fn computer(
    state: Option<&State>,
    outputs: Option<&Outputs>,
    is_old: bool,
    computer: Option<&Computer>,
) -> Vec<Fact> {
    let of_engine = |fact| if is_old { old(vec![fact]) } else { vec![fact] };
    let first = state.map(|_| of_engine(takes(outputs)));
    let last = state.map(|state| of_engine(disk(state, outputs)));
    let loads = vec![
        load("Procesor", computer.map(|it| it.processor)),
        load("Grafická karta", computer.map(|it| it.card)),
    ];
    let more = computer.map(|it| vec![memory(it.memory_percent), clock(it.clock_locked)]);
    [first, Some(loads), last, more].into_iter().flatten().flatten().collect()
}

/// With less than a twentieth of it left programs begin to wait for the disk.
const FULL: u32 = 95;

fn memory(percent: Option<u32>) -> Fact {
    let (mood, says) = match percent {
        None => (Mood::Off, UNKNOWN.into()),
        Some(percent) => (if percent < FULL { Mood::Good } else { Mood::Bad }, format!("{percent} %")),
    };
    Fact::new(mood, "Pamäť", says)
}

/// With another time than the strih has, nothing fits together.
fn clock(is_locked: Option<bool>) -> Fact {
    let (mood, says) = match is_locked {
        None => (Mood::Off, UNKNOWN),
        Some(true) => (Mood::Good, "v takte"),
        Some(false) => (Mood::Bad, "mimo taktu"),
    };
    Fact::new(mood, "Hodiny", says).about("spoločný čas so strihom")
}

fn takes(outputs: Option<&Outputs>) -> Fact {
    let (mood, says) = match outputs.and_then(|it| it.pictures.takes_ms) {
        None => (Mood::Off, UNKNOWN.into()),
        Some(takes) => (if takes <= SLOT_MS { Mood::Good } else { Mood::Bad }, format!("{takes} ms")),
    };
    Fact::new(mood, "Obraz je hotový za", says).about(format!("najviac môže {SLOT_MS} ms"))
}

fn load(name: &'static str, load: Option<Load>) -> Fact {
    let Load { percent, celsius } = load.unwrap_or_default();
    let is_well = percent.is_none_or(|it| it < BUSY) && celsius.is_none_or(|it| it < HOT);
    let percent = percent.map(|it| format!("{it} %"));
    let celsius = celsius.map(|it| format!("{it} °C"));
    let mut both = [percent, celsius].into_iter().flatten();
    match both.next() {
        None => Fact::new(Mood::Off, name, UNKNOWN),
        Some(says) => Fact::new(if is_well { Mood::Good } else { Mood::Bad }, name, says)
            .more(both.next().unwrap_or_default()),
    }
}

fn disk(state: &State, outputs: Option<&Outputs>) -> Fact {
    let name = "Disk na záznam";
    let is_low = has_alert(state, AlertCode::DiskLow, None);
    let free = outputs.map(|it| it.recording.free_bytes);
    match state.recording.fits_hours {
        None => Fact::new(Mood::Off, name, UNKNOWN),
        Some(0) if free == Some(None) => Fact::new(Mood::Bad, name, "chýba").told(is_low),
        Some(hours) => {
            let kept = state.settings.as_ref().map(|it| u64::from(it.keep_free_gb) * 1_000_000_000);
            let is_full = free.flatten().zip(kept).is_some_and(|(free, kept)| free <= kept);
            let about = free.flatten().map(|free| format!("{} voľných", words::size(free)));
            let says = if is_full { "plný".into() } else { words::fits(hours) };
            Fact::new(if is_low { Mood::Bad } else { Mood::Good }, name, says)
                .about(about.unwrap_or_default())
                .told(is_low)
        }
    }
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
    let output = one("Kontrola výstupu", ProgramId::Final);
    [engine, both, pages, view, output].into_iter().flatten().collect()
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
    let fell = (it.restarts > 0).then(|| words::falls(it.restarts));
    let more: Vec<_> = [since, fell].into_iter().flatten().collect();
    Fact::new(mood, name, says).more(more.join(", "))
}
