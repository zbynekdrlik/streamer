//! The sound of the strih over Dante.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, bail, ensure};
use dlink::tape::{Counts, Tape, Taped};
use dlink::{Config, Phase, Place};
use grid_source::Slot;
use st_api::{DanteOutput, Settings, Signal, SoundInput};
use st_sound::{Frame, PICTURE, fade};
use tracing::{info, warn};

use crate::shown::RATE;

/// Places of the tape in a ms.
const MS: i64 = 48;

/// A channel of another device, as Dante writes it: `STREAM master L@soundgrid-pp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    name: String,
    device: String,
}

impl FromStr for Channel {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let (name, device) = text.split_once('@').context("it is written CHANNEL@DEVICE")?;
        Ok(Self { name: name.into(), device: device.into() })
    }
}

/// So long after its picture has gone out the sound leaves for whoever mixes. It has to be on the tape some 40 ms before,
/// and it is made with the picture. The rest is for a stall, such as those of 0.1 s that the driver of a card makes.
const BACK_MS: u32 = 150;

/// The device hears each sample 23.04 ms after it was sent: 1 ms for the network and the rest for this computer. Said here,
/// because `dlink` takes less for a device that also sends, and then the sound would no more fit the picture as measured.
const NETWORK_NS: u64 = 1_000_000;
const COMPUTER_NS: u64 = 22_041_666;

/// So much of it is there for packets that got lost: they count only within it when they are sent again. It does not make
/// the sound later, [`Timing::sound_ms`] is counted from before it.
const AGAIN_MS: i64 = 10;

/// The device with its two channels, left and right. It hears `hears`, unless Dante Controller has said something else,
/// which is kept in `file`.
pub fn device(name: String, file: PathBuf, rate: u32, hears: &[Channel]) -> Config {
    let device = Config::new(name, file)
        .rx(["Program L", "Program R"])
        .network_rate(rate)
        .network_latency_ns(NETWORK_NS)
        .receive_buffer_ns(COMPUTER_NS)
        .product("streamer", "streamer");
    (1..).zip(hears).fold(device, |device, (rx, it)| device.subscribe(rx, &it.name, &it.device))
}

/// Receives it on threads of its own, by its time.
pub struct Dante {
    taped: Taped,
    pub(crate) tape: Arc<Tape>,
    pub(crate) back: Option<Back>,
    timing: Timing,
    /// The last one before this, and the slot from which on it is another one.
    before: Option<(Slot, Timing)>,
    watch: Watch,
}

/// The sound of the program for whoever mixes.
pub(crate) struct Back {
    channels: [String; 2],
    pub(crate) tape: Arc<Tape>,
}

/// When the sound goes out. In ms after it was heard, and for the picture after it was captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub picture_ms: u32,
    pub sound_ms: u32,
}

impl Timing {
    /// The place of the first sample that goes out with the picture of this slot.
    pub(crate) fn begin(self, slot: Slot) -> u64 {
        // The slots and the places are both counted from 1970.
        let picture = slot.0 as i64 * PICTURE as i64;
        let later = (i64::from(self.picture_ms) - i64::from(self.sound_ms)) * MS;
        u64::try_from(picture + later).unwrap_or(0)
    }

    /// Where that lies on the tape of the Dante device.
    pub(crate) fn heard(self, slot: Slot) -> u64 {
        self.begin(slot) + (AGAIN_MS * MS) as u64
    }

    /// The place at which the sound of this slot leaves again.
    pub(crate) fn leaves(self, slot: Slot) -> u64 {
        slot.0 * PICTURE as u64 + u64::from(self.picture_ms + BACK_MS) * MS as u64
    }
}

impl Dante {
    /// The device `config` says, with two channels that it hears. In two more, `sends`, the sound of the program goes out,
    /// left and right; without names it sends nothing. It waits for its network by itself.
    pub fn start(config: Config, place: Place, timing: Timing, sends: Vec<String>) -> anyhow::Result<Self> {
        let sound_ms = timing.sound_ms;
        // All of a slot has to be there then, and up to 12 ms pass until it is on the tape. The tape keeps ten seconds.
        let all = Settings::SOUND_MS;
        ensure!(all.contains(&sound_ms), "{sound_ms} ms for the sound are not within {all:?}");
        let tape = Arc::<Tape>::default();
        let back = match <[String; 2]>::try_from(sends) {
            Ok(channels) => Some(Back { channels, tape: Arc::default() }),
            Err(none) if none.is_empty() => None,
            Err(names) => bail!("{names:?} to send, and not a left and a right one"),
        };
        let taped = match &back {
            Some(back) => {
                let config = config.tx(back.channels.clone());
                Taped::start_both(config, place, Arc::clone(&tape), Arc::clone(&back.tape))
            }
            None => Taped::start(config, place, Arc::clone(&tape)),
        }?;
        Ok(Self { taped, tape, back, timing, before: None, watch: Watch::default() })
    }

    /// Notes whether the sound of this slot is there. To be asked once for each, when it has to be heard.
    pub fn look(&mut self, slot: Slot) {
        self.watch.look(self.tape.reaches(self.timing.heard(slot) + PICTURE as u64));
    }

    /// From this slot on the sound goes out so long after it was heard.
    pub fn goes_after(&mut self, sound_ms: u32, slot: Slot) {
        let timing = Timing { sound_ms, ..self.timing };
        if timing != self.timing {
            info!("the sound goes out {sound_ms} ms after it was heard, before {}", self.timing.sound_ms);
            self.before = Some((slot, std::mem::replace(&mut self.timing, timing)));
        }
    }

    /// The sound for the picture of a slot, silence where nothing came.
    pub fn sound(&self, slot: Slot) -> [Frame; PICTURE] {
        let of = |timing: Timing| cut(&self.tape, timing.heard(slot));
        match self.before {
            // One goes over into the other, so that nobody hears a click.
            Some((first, before)) if slot == first => fade(&of(before), &of(self.timing), 0, 1),
            _ => of(self.timing),
        }
    }

    /// This sound goes out with the picture of the slot. Whoever mixes hears it a moment later.
    pub fn went_out(&self, slot: Slot, sound: &[Frame; PICTURE]) {
        if let Some(back) = &self.back {
            back.tape.write(self.timing.leaves(slot), sound);
        }
    }

    /// How that goes. None without channels for it.
    pub fn back(&self) -> Option<DanteOutput> {
        let channels = self.back.as_ref()?.channels.clone();
        let runs = self.taped.kept().state().phase == Phase::Running;
        let signal = if runs { Signal::Ok } else { Signal::Lost };
        Some(DanteOutput { channels, signal, is_taken: self.taped.taken(), silent: self.taped.sent().silent })
    }

    /// What has come until now.
    pub fn input(&self) -> SoundInput {
        counted(self.timing, self.taped.comes(), self.taped.counts(), &self.watch)
    }
}

pub(crate) fn cut(tape: &Tape, begin: u64) -> [Frame; PICTURE] {
    let mut sound = [[0.0; 2]; PICTURE];
    sound.copy_from_slice(&tape.read(begin, PICTURE));
    sound
}

/// Whether the sound is there when it has to be heard. `dlink` counts what never came; this is about its thread, which can
/// be held up or gone.
#[derive(Default)]
struct Watch {
    has_come: bool,
    /// Slots in a row with it, and without the whole of it.
    there: u64,
    missing: u64,
    /// So many slots were without it in the outage that goes on.
    outage: Option<u64>,
    outages: u64,
}

impl Watch {
    fn look(&mut self, is_there: bool) {
        if is_there {
            (self.has_come, self.there, self.missing) = (true, self.there + 1, 0);
            // One that comes and goes is told once.
            if let Some(slots) = self.outage.take_if(|_| self.there >= RATE) {
                info!("the sound of the strih is there again, {slots} pictures went without the whole of it");
            }
            return;
        }
        (self.there, self.missing) = (0, self.missing + 1);
        match &mut self.outage {
            Some(slots) => *slots += 1,
            None if self.has_come => {
                self.outage = Some(1);
                self.outages += 1;
                warn!("the sound of the strih is not there in time");
            }
            None => {}
        }
    }

    /// Two seconds were without the whole of it, at once or in one outage that comes and goes.
    fn is_late(&self) -> bool {
        self.missing.max(self.outage.unwrap_or(0)) >= 2 * RATE
    }
}

fn counted(timing: Timing, comes: bool, counts: Counts, watch: &Watch) -> SoundInput {
    let signal = match (comes, counts.packets) {
        (true, _) if watch.is_late() => Signal::Late,
        (true, _) => Signal::Ok,
        (false, 0) => Signal::Off,
        (false, _) => Signal::Lost,
    };
    SoundInput {
        signal,
        delay_ms: timing.sound_ms,
        packets: counts.packets,
        lost: counts.lost,
        gaps: counts.gaps,
        underruns: counts.jumps + watch.outages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMING: Timing = Timing { picture_ms: 893, sound_ms: 147 };

    /// What a device was told: which channel of its own hears which of which device.
    fn told(hears: &[&str]) -> Result<Vec<(usize, String, String)>, Vec<String>> {
        let hears: Vec<Channel> = hears.iter().map(|it| it.parse().unwrap()).collect();
        let device = device("stream-pp-streamer".into(), "dante.toml".into(), 96_000, &hears).device()?;
        Ok(device.subscribe.into_iter().map(|it| (it.rx, it.tx_channel, it.tx_device)).collect())
    }

    #[test]
    fn the_device_hears_left_and_right_where_it_was_told() {
        let both = told(&["STREAM master L@soundgrid-pp", "STREAM master R@soundgrid-pp"]).unwrap();
        let from = |rx, name: &str| (rx, name.to_owned(), "soundgrid-pp".to_owned());
        assert_eq!(both, [from(1, "STREAM master L"), from(2, "STREAM master R")]);
        assert_eq!(told(&[]).unwrap(), [], "Dante Controller says it");
        assert!("STREAM master L".parse::<Channel>().is_err());
        assert!(told(&["a@b", "b@b", "c@b"]).is_err() && told(&["L@"]).is_err());
    }

    /// A packet that got lost counts until then when it is sent again: 1 ms and 22.04 ms, as with OBS.
    #[test]
    fn what_got_lost_has_as_long_to_come_again_whether_it_also_sends() {
        let hears = device("stream-snv-streamer".into(), "dante.toml".into(), 96_000, &[]);
        let sends = hears.clone().tx(["PGM L", "PGM R"]);
        for device in [hears, sends] {
            assert_eq!(device.device().unwrap().latency_ns, 23_041_666);
        }
    }

    /// The picture is seen 893 ms after it was captured. What is heard then came 147 ms before that.
    #[test]
    fn the_sound_is_the_one_that_goes_out_with_the_picture() {
        let slot = Slot(53_956_800_000);
        let second = 53_956_800_000 / 30;
        assert_eq!(TIMING.begin(slot), second * 48_000 + (893 - 147) * 48);
        assert_eq!(TIMING.begin(Slot(slot.0 + 1)), TIMING.begin(slot) + 1600);
        let later = Timing { picture_ms: 100, sound_ms: 364 };
        assert_eq!(later.begin(slot), second * 48_000 - 264 * 48);
        assert_eq!(later.begin(Slot(0)), 0, "there is nothing before 1970");
        // The device holds it 10 ms longer than when that was measured.
        assert_eq!(TIMING.heard(slot), TIMING.begin(slot) + 480);
    }

    #[test]
    fn what_did_not_come_is_silent() {
        let tape = Tape::default();
        let frames: Vec<Frame> = (0..2000).map(|n| [n as f32 / 2000.0, -0.5]).collect();
        tape.write(1_000_000, &frames);
        let whole = cut(&tape, 1_000_100);
        assert_eq!((whole[0], whole[1599]), (frames[100], frames[1699]));
        let end = cut(&tape, 1_001_000);
        assert_eq!((end[999], end[1000], end[1599]), (frames[1999], [0.0; 2], [0.0; 2]));
    }

    #[test]
    fn each_count_has_its_name() {
        let counts = Counts { packets: 1, lost: 2, gaps: 3, jumps: 4 };
        let watch = Watch { outages: 5, ..Watch::default() };
        let input =
            SoundInput { signal: Signal::Ok, delay_ms: 147, packets: 1, lost: 2, gaps: 3, underruns: 9 };
        assert_eq!(counted(TIMING, true, counts, &watch), input);
        assert_eq!(counted(TIMING, false, counts, &watch).signal, Signal::Lost);
        assert_eq!(counted(TIMING, false, Counts::default(), &watch).signal, Signal::Off);
    }

    /// As with a thread that is gone: `dlink` still says that it comes.
    #[test]
    fn sound_that_comes_too_late_for_seconds_is_said() {
        let mut watch = Watch::default();
        let mut signals = Vec::new();
        for n in 0..70 {
            watch.look(n == 61);
            signals.push(counted(TIMING, true, Counts::default(), &watch).signal);
        }
        let expected = |n| if (59..61).contains(&n) { Signal::Late } else { Signal::Ok };
        assert_eq!(signals, (0..70).map(expected).collect::<Vec<_>>());
        (0..60).for_each(|_| watch.look(false));
        assert_eq!(counted(TIMING, false, Counts::default(), &watch).signal, Signal::Off, "it does not come");
    }

    /// A thread that is held up again and again.
    #[test]
    fn sound_with_a_hole_every_second_time_is_late() {
        let mut watch = Watch::default();
        let mut late = Vec::new();
        for n in 0..240 {
            watch.look(n >= 200 || n % 2 == 0);
            if counted(TIMING, true, Counts::default(), &watch).signal == Signal::Late {
                late.push(n);
            }
        }
        // From the 60th hole on until there was none for a second.
        assert_eq!(late, (119..229).collect::<Vec<_>>());
        assert_eq!(watch.outages, 1);
    }

    #[test]
    fn a_delay_that_the_tape_does_not_have_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let start = |sound_ms| {
            let place = Place::Iface("no-such-net".into());
            Dante::start(config.clone(), place, Timing { sound_ms, ..TIMING }, vec![])
                .map(drop)
                .map_err(|e| e.to_string())
        };
        for right in [65, 9000] {
            assert_eq!(start(right), Ok(()));
        }
        // The first ones are heard before they came, the others when they are not kept any more.
        for wrong in [0, 20, 64, 9001, 10_100] {
            assert!(start(wrong).is_err(), "{wrong} ms");
        }
    }

    #[test]
    fn another_delay_goes_over_from_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let mut dante = Dante::start(config, Place::Iface("no-such-net".into()), TIMING, vec![]).unwrap();
        // What goes out with the first slot is 0.25, and what came a slot before it -0.25.
        let slot = Slot(53_956_800_000);
        let begin = TIMING.heard(slot);
        dante.tape.write(begin - 1600, &[[-0.25; 2]; 1600]);
        dante.tape.write(begin, &[[0.25; 2]; 3200]);
        dante.tape.write(begin + 3200, &[[0.5; 2]; 1600]);
        dante.goes_after(TIMING.sound_ms, slot);
        assert!(dante.before.is_none(), "it is so already");
        // Nearly a slot later, so the one before comes again.
        dante.goes_after(TIMING.sound_ms + 33, slot);
        assert_eq!(dante.input().delay_ms, 180);
        let next = |n| dante.sound(Slot(slot.0 + n));
        let sound = next(0);
        assert_eq!((sound[0], sound[800]), ([0.25; 2], [0.0; 2]));
        // At its end is what comes after that one.
        assert!(
            sound[..1584].windows(2).all(|two| (two[0][0] - two[1][0]).abs() < 0.01),
            "nobody hears a click"
        );
        // From then on nothing is left of the delay before.
        for n in [1, 2] {
            assert!(next(n) == cut(&dante.tape, begin + n * 1600 - 33 * 48), "{n}");
        }
    }

    #[test]
    fn it_waits_for_its_network() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let place = || Place::Iface("no-such-net".into());
        let dante = Dante::start(config.clone(), place(), TIMING, vec![]).unwrap();
        assert_eq!(dante.input().signal, Signal::Off);
        assert_eq!(dante.sound(Slot(53_956_800_000)), [[0.0; 2]; PICTURE]);
        assert!(
            Dante::start(config.rx(["L"]), place(), TIMING, vec![]).is_err(),
            "one channel is not enough"
        );
    }

    #[test]
    fn the_program_leaves_again_a_moment_after_its_picture() {
        let folder = tempfile::tempdir().unwrap();
        let start = |sends: &[&str]| {
            let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
            let sends = sends.iter().map(|it| it.to_string()).collect();
            Dante::start(config, Place::Iface("no-such-net".into()), TIMING, sends)
        };
        let slot = Slot(53_956_800_000);
        let sound = |n: u64| [[n as f32 / 4.0, -0.5]; PICTURE];
        let nowhere = start(&[]).unwrap();
        nowhere.went_out(slot, &sound(1));
        assert_eq!(nowhere.back(), None);

        let dante = start(&["PGM L", "PGM R"]).unwrap();
        (0..3).for_each(|n| dante.went_out(Slot(slot.0 + n), &sound(n)));
        let tape = &dante.back.as_ref().unwrap().tape;
        let second = 53_956_800_000 / 30;
        let leaves = second * 48_000 + (893 + 150) * 48;
        let expected: Vec<Frame> = (0..3).flat_map(sound).collect();
        assert!(tape.read(leaves, 3 * PICTURE) == expected && !tape.reaches(leaves + 3 * 1600 + 1));
        let channels = ["PGM L", "PGM R"].map(String::from);
        let off = DanteOutput { channels, signal: Signal::Lost, is_taken: false, silent: 0 };
        assert_eq!(dante.back(), Some(off), "its network is not there");
        assert!(start(&["PGM L"]).is_err());
    }
}
