//! A broadcast out of a few flat pictures and tones, to the last packet.

use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use grid_source::{Slot, Tick};
use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{Encoder, EncoderConfig, RateControlMode};
use openh264::formats::{YUVSlices, YUVSource};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use st_api::{
    AlertCode, Ask, BroadcastSent, Encoding, Inputs, OnAir, Outcome, Outputs, PictureEncoding, PicturesMade,
    RecordingWritten, Second, Settings, Signal, SoundEncoding, SoundInput, SourceId, State, StreamerApi,
    Writing,
};
use st_beside::pages::Wants;
use st_beside::reel::Room;
use st_beside::sound::{Sounds, sounds};
use st_beside::written::{Run, Writings, Written, writings};
use st_core::{Now, Setup};
use st_desk::Desk;
use st_engine::{Engine, KEY_MS, Maker, Out, Packets, Pictures, Shown, Sources, Way};
use st_picture::{Picture, Plan, Program, Share, Size, cpu};
use st_send::{Packet, Queue};
use st_sound::{Frame, PICTURE};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::Packet as Sent;
use symphonia_core::units::{Duration, Timestamp};
use tokio::sync::{mpsc, oneshot, watch};
use wstack_state::{Link, Request};

/// The slot of the first picture, some time in 2026.
const FIRST: u64 = 53_956_800_000;
/// So many slots later it goes out.
const LATE: u64 = 26;
const WIDTH: usize = 64;
const HEIGHT: usize = 32;
/// Bits a second, so 8.694 GB an hour.
const BITS: u32 = 19_320_000;

/// The brightness of a source's picture, and how many times its tone swings in the sound of a picture.
fn look(source: SourceId) -> (u8, f64) {
    match source {
        SourceId::Pre => (60, 20.0),
        SourceId::Pro => (180, 50.0),
        _ => (120, 80.0),
    }
}

/// What the sources have, and which slots they were asked for.
#[derive(Default)]
struct Rig {
    /// These have no picture.
    dark: Vec<SourceId>,
    /// The sound of the strih does not come.
    is_silent: bool,
    pictures: Vec<(SourceId, u64)>,
    sound: Vec<(SourceId, u64)>,
    /// The last one that was given as the preview.
    preview: Option<u8>,
    /// The slots that a picture was made for.
    made: Vec<u64>,
    /// How long one is said to take.
    takes_us: Option<u64>,
    /// How long after it was heard the sound goes out, and from which slot on.
    delays: Vec<(u32, u64)>,
    /// Whether PRE and POST have an address.
    pages: Vec<[bool; 2]>,
}

impl Rig {
    /// The slots for which this one was asked for its picture.
    fn asked(&self, source: SourceId) -> Vec<u64> {
        self.pictures.iter().filter(|(of, _)| *of == source).map(|it| it.1).collect()
    }
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Rig>>);

impl Sources for Shared {
    type Picture = u8;

    fn picture(&mut self, source: SourceId, slot: Slot) -> Option<u8> {
        let mut rig = self.0.lock().unwrap();
        rig.pictures.push((source, slot.0));
        (!rig.dark.contains(&source)).then_some(look(source).0)
    }

    fn signal(&self, source: SourceId) -> Signal {
        if self.0.lock().unwrap().dark.contains(&source) { Signal::Off } else { Signal::Ok }
    }

    fn sound(&mut self, source: SourceId, slot: Slot) -> [Frame; PICTURE] {
        self.0.lock().unwrap().sound.push((source, slot.0));
        std::array::from_fn(|n| [(0.5 * (TAU * look(source).1 * n as f64 / PICTURE as f64).sin()) as f32; 2])
    }

    fn goes_after(&mut self, sound_ms: u32, slot: Slot) {
        self.0.lock().unwrap().delays.push((sound_ms, slot.0));
    }

    fn has_pages(&mut self, there: [bool; 2]) {
        self.0.lock().unwrap().pages.push(there);
    }

    fn inputs(&self) -> Inputs {
        let signal = if self.0.lock().unwrap().is_silent { Signal::Lost } else { Signal::Ok };
        let sound = SoundInput { signal, delay_ms: 147, packets: 1, lost: 2, gaps: 3, underruns: 4 };
        Inputs { since_ms: 7, picture: None, sound: Some(sound) }
    }
}

/// As the card does it, but on the processor and small.
struct Small {
    encoder: Encoder,
    packets: Packets,
    rig: Shared,
}

impl Maker<u8> for Small {
    fn make(
        &mut self,
        number: i64,
        slot: Slot,
        sources: Pictures<Option<u8>>,
        shown: Shown<SourceId>,
        preview: SourceId,
        is_key: bool,
    ) -> anyhow::Result<()> {
        let mut rig = self.rig.0.lock().unwrap();
        rig.preview = *sources.of(preview);
        rig.made.push(slot.0);
        drop(rig);
        let shown = shown.map(|source| *sources.of(source));
        let size = Size::new(WIDTH, HEIGHT)?;
        let share = shown.fade.map(|fade| Share::of(fade.passed, fade.all));
        let greys = [Some(shown.first), shown.fade.map(|fade| fade.to)];
        // A source without a picture is black.
        let planes = greys.map(|grey| {
            let grey = grey?.unwrap_or(16);
            Some([vec![grey; WIDTH * HEIGHT], vec![128; WIDTH / 2 * HEIGHT]])
        });
        let picture = |of: usize| {
            let [y, c] = planes[of].as_ref()?;
            Some(Picture::new(size, y, c, c).unwrap())
        };
        let fade = picture(1).zip(share);
        let mut program = Program::of(size);
        cpu::draw(&Plan { first: picture(0).unwrap(), fade }, &mut program)?;
        let [u, v] = [0, 1].map(|n| program.uv().iter().skip(n).step_by(2).copied().collect::<Vec<_>>());
        let (width, height) = (2 * WIDTH, 2 * HEIGHT);
        let yuv = YUVSlices::new((program.y(), &u, &v), (width, height), (width, width / 2, width / 2));
        if is_key {
            self.encoder.force_intra_frame();
        }
        let data = self.encoder.encode(&yuv)?.to_vec();
        let packet = Packet::Picture(st_send::Picture { slot: number, is_key, data });
        self.packets.put(packet);
        Ok(())
    }

    fn takes(&self) -> Option<std::time::Duration> {
        self.rig.0.lock().unwrap().takes_us.map(std::time::Duration::from_micros)
    }

    fn seconds(&self) -> Vec<Second> {
        vec![Second { longest_ms: 5, left_out: 1, kbit: 9 }]
    }
}

fn encoding() -> Encoding {
    let picture = PictureEncoding {
        codec: "H.264".into(),
        by: "the processor".into(),
        width: 128,
        height: 64,
        per_second: 30,
        kbit: 1,
        key_ms: KEY_MS,
    };
    Encoding { picture, sound: SoundEncoding { codec: "AAC".into(), kbit: 2, hz: 3, channels: 4 } }
}

struct Bench {
    engine: Engine<Shared, Small>,
    rig: Shared,
    requests: mpsc::Sender<Request<StreamerApi>>,
    queue: Arc<Queue>,
    /// The broadcast that is wanted, and what is said about it.
    wanted: watch::Receiver<Option<u64>>,
    tell: watch::Sender<Option<(u64, bool)>>,
    /// The same of the recording.
    reel: Arc<Queue>,
    to_record: watch::Receiver<Option<u64>>,
    tell_file: watch::Sender<Option<(u64, Option<String>)>>,
    room: watch::Sender<Option<Room>>,
    finished: watch::Sender<Option<String>>,
    free: watch::Receiver<u64>,
    pages: watch::Receiver<Wants>,
    sounds: Sounds,
    writings: Writings,
    slot: u64,
    /// Slots since the start, also those that were missed.
    passed: u64,
    /// So many of them have only their sound, as the engine says.
    left_out: u64,
    /// So much later than its slot it is woken.
    late_ms: u64,
    /// What was made until now.
    pictures: Vec<st_send::Picture>,
    sound: Vec<st_send::Sound>,
}

impl Bench {
    fn new() -> Self {
        let setup = Setup {
            version: "1.2.3".into(),
            box_name: "stream-test".into(),
            settings: Settings { fade_ms: 500, ..Settings::default() },
            people: vec!["companion".into()],
        };
        let desk = Desk::open(setup, None, Now { wall_ms: 1_000, run_ms: 0 }).unwrap();
        let (requests, taken) = mpsc::channel(64);
        let (rig, queue, reel) = (Shared::default(), Arc::<Queue>::default(), Arc::<Queue>::default());
        let config = EncoderConfig::new().rate_control_mode(RateControlMode::Off).skip_frames(false);
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config).unwrap();
        let ((want, wanted), (tell, told)) = (watch::channel(None), watch::channel(None));
        let air = Way { queue: Arc::clone(&queue), wanted: want, told };
        let ((want, to_record), (tell_file, told)) = (watch::channel(None), watch::channel(None));
        let (sounds, writings) = (sounds(), writings());
        let reel_way = Way { queue: Arc::clone(&reel), wanted: want, told };
        let (room, told) = watch::channel(None);
        let (finished, complete) = watch::channel(None);
        let ((stays, free), (want, pages)) = (watch::channel(0), watch::channel(Wants::default()));
        let out = Out {
            air,
            reel: reel_way,
            room: told,
            finished: complete,
            free: stays,
            pages: want,
            sounds: sounds.clone(),
            writings: writings.clone(),
            to: "rtmp://here:1/live/test".into(),
            late: LATE,
            size: (2 * WIDTH as u32, 2 * HEIGHT as u32),
            bits: BITS,
            encoding: encoding(),
        };
        let maker = Small { encoder, packets: out.packets(), rig: rig.clone() };
        let engine = Engine::new(desk, taken, rig.clone(), maker, 320_000, FIRST as i64, out).unwrap();
        queue.open();
        Self {
            engine,
            rig,
            requests,
            queue,
            wanted,
            tell,
            reel,
            to_record,
            tell_file,
            room,
            finished,
            free,
            pages,
            sounds,
            writings,
            slot: FIRST,
            passed: 0,
            left_out: 0,
            late_ms: 0,
            pictures: Vec::new(),
            sound: Vec::new(),
        }
    }

    /// The next slot, after `missed` others.
    fn beat(&mut self, missed: u64) {
        self.slot += missed;
        self.passed += missed + 1;
        let run_ms = self.passed * 100 / 3 + self.late_ms;
        let now = Now { wall_ms: 1_000 + run_ms, run_ms };
        self.left_out += self.engine.beat(Tick { slot: Slot(self.slot), missed }, now).unwrap();
        self.slot += 1;
        while let Some(packet) = self.queue.take().now_or_never() {
            match packet {
                Packet::Picture(picture) => self.pictures.push(picture),
                Packet::Sound(sound) => self.sound.push(sound),
            }
        }
    }

    fn beats(&mut self, n: u64) -> &mut Self {
        (0..n).for_each(|_| self.beat(0));
        self
    }

    /// It is done with the next slot.
    fn ask(&mut self, name: &str, args: Value) -> oneshot::Receiver<Outcome> {
        let command = serde_json::from_value(json!({"name": name, "args": args})).unwrap();
        let (reply, answer) = oneshot::channel();
        let request = Request::Command { command, client: Some("companion".into()), reply };
        self.requests.try_send(request).unwrap();
        answer
    }

    fn state(&mut self) -> State {
        let (reply, mut watch) = oneshot::channel();
        self.requests.try_send(Request::Watch { reply }).unwrap();
        self.beat(0);
        watch.try_recv().unwrap().state
    }

    /// It is answered with the next slot.
    fn question<T: DeserializeOwned + Send + 'static>(&mut self, ask: Ask) -> T {
        let (link, mut taken) = Link::<StreamerApi>::new();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        runtime.block_on(async {
            let asked = tokio::spawn(async move { link.ask(ask).await });
            self.requests.try_send(taken.recv().await.unwrap()).unwrap();
            self.beat(0);
            asked.await.unwrap().unwrap()
        })
    }

    fn outputs(&mut self) -> Outputs {
        self.question(Ask::Outputs)
    }

    /// The number and the brightness of each picture until now.
    fn seen(&self) -> Vec<(u64, i32)> {
        seen(&self.pictures)
    }

    /// How loud a source is in each picture until now.
    fn heard(&self, source: SourceId) -> Vec<f64> {
        heard(self.engine.config(), &self.sound, source)
    }
}

/// The number and the brightness of each picture.
fn seen(pictures: &[st_send::Picture]) -> Vec<(u64, i32)> {
    let mut decoder = Decoder::new().unwrap();
    let mut look = |picture: &st_send::Picture| {
        let yuv = decoder.decode(&picture.data).unwrap().expect("no picture");
        assert_eq!(yuv.dimensions(), (2 * WIDTH, 2 * HEIGHT));
        let sum: i32 = yuv.y().iter().map(|y| i32::from(*y)).sum();
        (picture.slot as u64 - FIRST, sum / yuv.y().len() as i32)
    };
    pictures.iter().map(&mut look).collect()
}

/// How loud a source is in each slot, 1 for as loud as it is alone.
fn heard(config: &[u8], sound: &[st_send::Sound], source: SourceId) -> Vec<f64> {
    let mut how = AudioCodecParameters::new();
    how.for_codec(CODEC_ID_AAC).with_extra_data(config.into());
    let mut decoder = AacDecoder::try_new(&how, &AudioDecoderOptions::default()).unwrap();
    let mut all = Vec::new();
    for packet in sound {
        let sent = Sent::new(0, Timestamp::ZERO, Duration::ZERO, packet.data.clone());
        let mut samples = Vec::<f32>::new();
        decoder.decode(&sent).unwrap().copy_to_vec_interleaved(&mut samples);
        all.extend(samples.iter().step_by(2).map(|sample| f64::from(*sample)));
    }
    let before = (FIRST * PICTURE as u64) as i64 - sound[0].at;
    let strength = |piece: &[f64; PICTURE]| {
        let turn = |n: usize| TAU * look(source).1 * n as f64 / PICTURE as f64;
        let swing: f64 = piece.iter().enumerate().map(|(n, sample)| sample * turn(n).sin()).sum();
        swing * 2.0 / PICTURE as f64 / 0.5
    };
    all[before as usize..].as_chunks::<PICTURE>().0.iter().map(strength).collect()
}

#[test]
fn everybody_hears_the_settings_first_and_when_they_change() {
    let mut bench = Bench::new();
    bench.beats(3);
    assert_eq!(bench.rig.0.lock().unwrap().delays, [(65, FIRST)]);
    assert_eq!(
        (*bench.free.borrow_and_update(), bench.pages.borrow_and_update().clone()),
        (5_000_000_000, Wants::default())
    );
    let set = json!({"soundMs": 300, "keepFreeGb": 20, "pre": "http://a/", "post": "http://b/"});
    let _done = bench.ask("settings", set.clone());
    let _same = bench.ask("settings", set);
    bench.beats(3);
    // The slot of the command has it already.
    assert_eq!(bench.rig.0.lock().unwrap().delays, [(65, FIRST), (300, FIRST + 3)]);
    assert_eq!(*bench.free.borrow_and_update(), 20_000_000_000);
    let wants = |reloads| Wants { addresses: ["http://a/".into(), "http://b/".into()], reloads };
    assert_eq!(*bench.pages.borrow_and_update(), wants([0, 0]));
    assert_eq!(bench.rig.0.lock().unwrap().pages, [[false; 2], [true; 2]]);
    let _again = bench.ask("reload", json!({"source": "post"}));
    bench.beats(1);
    assert_eq!(*bench.pages.borrow_and_update(), wants([0, 1]));
    bench.beats(2);
    assert!(!bench.pages.has_changed().unwrap() && !bench.free.has_changed().unwrap());
}

#[test]
fn it_makes_a_picture_and_its_sound_for_each_slot() {
    let mut bench = Bench::new();
    bench.beats(12);
    let expected: Vec<_> = (0..12).map(|n| (n, 60)).collect();
    assert_eq!(bench.seen(), expected, "it begins with PRE");
    // The encoder gives the sound a packet later.
    let loud = bench.heard(SourceId::Pre);
    assert!(loud.len() >= 10 && loud.iter().all(|loud| (loud - 1.0).abs() < 0.02), "{loud:?}");
    assert!(bench.heard(SourceId::Pro).iter().all(|loud| loud.abs() < 0.02));
    let rig = bench.rig.0.lock().unwrap();
    let slots: Vec<_> = (FIRST..FIRST + 12).map(|slot| (SourceId::Pre, slot)).collect();
    assert_eq!(rig.sound, slots);
    for source in [SourceId::Pre, SourceId::Pro, SourceId::Post] {
        assert_eq!(
            rig.asked(source),
            (FIRST..FIRST + 12).collect::<Vec<_>>(),
            "{source:?} is counted in every slot"
        );
    }
    assert!(rig.asked(SourceId::Test).is_empty(), "it is only looked at while it is somewhere");
}

/// Somebody can put another one into the preview meanwhile.
#[test]
fn test_is_made_until_it_has_faded_away() {
    let mut bench = Bench::new();
    let _cut = bench.ask("program", json!({"source": "test", "kind": "cut"}));
    bench.beats(2);
    let _fade = bench.ask("program", json!({"source": "post", "kind": "fade"}));
    bench.beats(3);
    let _next = bench.ask("preview", json!({"source": "pro"}));
    bench.beats(20);
    let asked = bench.rig.0.lock().unwrap().asked(SourceId::Test);
    assert_eq!(asked, (FIRST..FIRST + 2 + 15).collect::<Vec<_>>());
}

#[test]
fn test_is_made_only_while_it_is_somewhere() {
    let mut bench = Bench::new();
    bench.beats(2);
    for (command, args) in [
        ("preview", json!({"source": "test"})),
        ("program", json!({"source": "test", "kind": "cut"})),
        ("program", json!({"source": "pre", "kind": "cut"})),
        ("preview", json!({"source": "pro"})),
    ] {
        let _answer = bench.ask(command, args);
        bench.beats(3);
    }
    // It is in the preview, on the air, in the preview again, and gone.
    let asked = bench.rig.0.lock().unwrap().asked(SourceId::Test);
    assert_eq!(asked, (FIRST + 2..FIRST + 11).collect::<Vec<_>>());
}

/// The preview has its sound only for whoever listens, and nobody waits for a slow one.
#[test]
fn what_there_is_to_hear_is_given_while_somebody_listens() {
    let mut bench = Bench::new();
    bench.beats(3);
    let _answer = bench.ask("preview", json!({"source": "post"}));
    let mut listens = bench.sounds.subscribe();
    bench.beats(1);
    bench.beat(2);
    let pieces: Vec<_> = std::iter::from_fn(|| listens.try_recv().ok()).collect();
    assert_eq!(pieces.iter().map(|it| it.slot as u64 - FIRST - LATE).collect::<Vec<_>>(), [3, 4, 5, 6]);
    for piece in pieces {
        let tone = |source| bench.rig.clone().sound(source, Slot(0)).to_vec();
        assert!(piece.program == tone(SourceId::Pre) && piece.preview == tone(SourceId::Post));
    }
    bench.beats(100);
    assert!(listens.try_recv().is_err(), "it has missed some");
    drop(listens);
    bench.rig.0.lock().unwrap().sound.clear();
    bench.beats(2);
    let asked: Vec<_> = bench.rig.0.lock().unwrap().sound.iter().map(|(source, _)| *source).collect();
    assert_eq!(asked, [SourceId::Pre; 2]);
}

/// The same packets as go to restreamer, with the broadcast to which they belong.
#[test]
fn what_is_encoded_is_given_while_somebody_shows_it() {
    let mut bench = Bench::new();
    bench.beats(3);
    let mut shows = bench.writings.subscribe();
    let (pictures, sound) = (bench.pictures.len(), bench.sound.len());
    bench.beats(5);
    let _answer = bench.ask("broadcast", json!({"on": true}));
    bench.beats(5);
    let number = bench.wanted.borrow().expect("it is wanted");
    let given: Vec<_> = std::iter::from_fn(|| shows.try_recv().ok()).collect();
    let (mut given_pictures, mut given_sound) = (Vec::new(), Vec::new());
    for Written { run, packet } in given.iter().map(|it| &**it) {
        match packet {
            Packet::Picture(picture) => {
                let is_on = picture.slot as u64 >= FIRST + 8;
                let expected = is_on.then(|| Run { number, to: "rtmp://here:1/live/test".into() });
                assert_eq!(*run, expected, "{}", picture.slot);
                given_pictures.push(picture.clone());
            }
            Packet::Sound(sound) => given_sound.push(sound.clone()),
        }
    }
    assert_eq!(given_pictures, bench.pictures[pictures..]);
    assert_eq!(given_sound, bench.sound[sound..]);
}

/// Each of them says once that it needs a key picture.
#[test]
fn one_key_picture_is_enough_for_both() {
    let mut bench = Bench::new();
    bench.beats(10);
    bench.queue.open();
    bench.reel.open();
    bench.beats(5);
    let is_key: Vec<_> = bench.pictures[10..].iter().map(|picture| picture.is_key).collect();
    assert_eq!(is_key, [true, false, false, false, false]);
}

/// However much comes at once, the slot has its time: the rest is done with the next ones.
#[test]
fn a_flood_does_not_hold_up_a_slot() {
    let mut bench = Bench::new();
    let _answer = bench.ask("recording", json!({"on": true}));
    let before = bench.beats(3).state().rev;
    for n in 0..1000 {
        bench.tell_file.send(Some((1, Some(format!("{n}.mkv"))))).unwrap();
    }
    let now = bench.beats(1).state();
    assert_eq!(now.recording.file.as_deref(), Some("999.mkv"));
    assert!(now.rev - before <= 2, "{} changes in one slot", now.rev - before);

    let mut answers: Vec<_> = (0..64).map(|_| bench.ask("preview", json!({"source": "post"}))).collect();
    let mut answered = || {
        let before = answers.len();
        answers.retain_mut(|answer| answer.try_recv().is_err());
        before - answers.len()
    };
    let in_a_slot = [(); 5].map(|()| {
        bench.beat(0);
        answered()
    });
    assert_eq!(in_a_slot, [16, 16, 16, 16, 0]);
}

#[test]
fn picture_and_sound_fade_together() {
    let mut bench = Bench::new();
    bench.beats(5);
    let mut answer = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beats(15);
    assert!(matches!(answer.try_recv().unwrap(), Outcome::Done(_)));
    // The state is that from before the slot in which it is asked for.
    assert_eq!([(); 2].map(|()| bench.state().transition.active), [true, false]);
    bench.beats(8);
    // 500 ms are 15 pictures, and the line begins with the one after the command.
    let share = |n: u64| (n.saturating_sub(5) as f64 / 15.0).min(1.0);
    let seen = bench.seen();
    assert_eq!(seen.len(), 30);
    for (n, grey) in seen {
        let expected = 60.0 + 120.0 * share(n);
        assert!((f64::from(grey) - expected).abs() <= 1.5, "{n}: {grey}, not {expected}");
    }
    let (pre, pro) = (bench.heard(SourceId::Pre), bench.heard(SourceId::Pro));
    assert!(pre.len() >= 28);
    for (n, (pre, pro)) in pre.into_iter().zip(pro).enumerate() {
        // The middle of the picture.
        let share = (share(n as u64) + share(n as u64 + 1)) / 2.0;
        assert!(
            (pro - share).abs() < 0.03 && (pre - 1.0 + share).abs() < 0.03,
            "{n}: {pre} {pro}, not {share}"
        );
    }
}

/// Of a fade the preview shows the picture that goes, and that one goes out as well.
#[test]
fn the_preview_is_what_the_state_says() {
    let mut bench = Bench::new();
    let below = |bench: &Bench| bench.rig.0.lock().unwrap().preview;
    let _post = bench.ask("preview", json!({"source": "post"}));
    bench.beats(1);
    assert_eq!(below(&bench), Some(120));
    let _take = bench.ask("take", json!({"kind": "fade"}));
    bench.beats(5);
    assert_eq!(below(&bench), Some(60));
    assert!((bench.seen()[5].1 - 76).abs() <= 1, "{:?}", bench.seen());
    bench.rig.0.lock().unwrap().dark = vec![SourceId::Pre];
    bench.beats(20);
    assert_eq!(below(&bench), None, "it has no picture");
    assert!((bench.seen()[25].1 - 120).abs() <= 1, "{:?}", bench.seen());
}

#[test]
fn a_cut_ends_a_fade_and_another_one_begins_anew() {
    let mut bench = Bench::new();
    let pro = json!({"source": "pro", "kind": "fade"});
    let _pro = bench.ask("program", pro.clone());
    bench.beats(5);
    let _cut = bench.ask("take", json!({"kind": "cut"}));
    bench.beats(2);
    let _post = bench.ask("program", json!({"source": "post", "kind": "fade"}));
    bench.beats(4);
    let greys: Vec<_> = bench.seen().into_iter().map(|(_, grey)| grey).collect();
    let expected = [60, 68, 76, 84, 92, 180, 180, 180, 176, 172, 168];
    let is_right = greys.iter().zip(expected).all(|(grey, expected)| (grey - expected).abs() <= 1);
    assert!(is_right && greys.len() == 11, "{greys:?}, not {expected:?}");
}

/// The sources still have the pictures of a short stall.
#[test]
fn slots_that_were_missed_are_made_afterwards() {
    let mut bench = Bench::new();
    bench.beats(4);
    let _pro = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beat(0);
    bench.beat(6);
    bench.beats(11);
    let seen = bench.seen();
    assert_eq!(seen.iter().map(|(n, _)| *n).collect::<Vec<_>>(), (0..23).collect::<Vec<_>>());
    // The fade goes on with the time.
    let is_right = |(n, grey): &(u64, i32)| grey.abs_diff(60 + 8 * (n.clamp(&4, &19) - 4) as i32) <= 1;
    assert!(seen.iter().all(is_right), "{seen:?}");
    let rig = bench.rig.0.lock().unwrap();
    assert_eq!(rig.asked(SourceId::Pro), (FIRST..FIRST + 23).collect::<Vec<_>>());
    assert_eq!(rig.made, (FIRST + LATE..FIRST + LATE + 23).collect::<Vec<_>>());
    drop(rig);
    let is_key: Vec<_> = bench.pictures.iter().map(|picture| picture.is_key).collect();
    assert_eq!(is_key.iter().filter(|is_key| **is_key).count(), 1);
}

/// When its pictures take longer than their slots, it would be later and later, and so would the sound.
#[test]
fn a_computer_that_is_too_slow_does_not_run_after_what_it_missed() {
    let mut bench = Bench::new();
    // Only a beat that missed fewer slots than the one before makes them afterwards, or the first one of a stall.
    [0, 2, 2, 1, 1, 0, 1].into_iter().for_each(|missed| bench.beat(missed));
    let numbers: Vec<_> = bench.seen().iter().map(|(n, _)| *n).collect();
    assert_eq!((&numbers[..], bench.left_out), (&[0, 1, 2, 3, 6, 7, 8, 10, 11, 12, 13][..], 3));
    let sound: Vec<_> = bench.rig.0.lock().unwrap().sound.iter().map(|it| it.1 - FIRST).collect();
    assert_eq!(sound, (0..14).collect::<Vec<_>>());
}

/// The Stream Deck and dcontroller read it in the state.
#[test]
fn silence_and_a_computer_that_is_too_slow_are_told() {
    let mut bench = Bench::new();
    let told = |bench: &mut Bench| bench.state().alerts.into_iter().map(|it| it.code).collect::<Vec<_>>();
    let _pro = bench.ask("preview", json!({"source": "pro"}));
    assert_eq!(told(bench.beats(2)), []);
    bench.rig.0.lock().unwrap().is_silent = true;
    assert_eq!(told(bench.beats(1)), [AlertCode::NoSound]);
    bench.rig.0.lock().unwrap().is_silent = false;
    assert_eq!(told(bench.beats(1)), []);
    for _ in 0..2 {
        bench.beat(2);
        assert_eq!((told(bench.beats(40)), bench.left_out), (vec![], 0), "they were made afterwards");
    }
    bench.beat(9);
    assert_eq!((told(bench.beats(40)), bench.left_out), (vec![], 3), "one stall is over");
    bench.beat(9);
    assert_eq!(told(bench.beats(1)), [AlertCode::PicturesMissing]);
}

#[test]
fn slots_that_were_missed_long_ago_have_sound_but_no_picture() {
    let mut bench = Bench::new();
    bench.beats(4);
    let _pro = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beat(0);
    bench.beat(9);
    bench.beats(8);
    let seen = bench.seen();
    let numbers: Vec<_> = seen.iter().map(|(n, _)| *n).collect();
    assert_eq!(numbers, (0..5).chain(8..23).collect::<Vec<_>>());
    assert_eq!(bench.left_out, 3);
    let made: Vec<_> = bench.rig.0.lock().unwrap().made.iter().map(|slot| slot - FIRST - LATE).collect();
    assert_eq!(made, numbers);
    // The fade goes on with the time and not with the pictures.
    assert_eq!((seen[4].1, seen[5].1), (60, 92));
    let slots: Vec<_> = bench.rig.0.lock().unwrap().sound.iter().map(|it| it.1 - FIRST).collect();
    assert_eq!(slots[..8], [0, 1, 2, 3, 4, 4, 5, 5], "each source in a fade");
    let places: Vec<_> = bench.sound.windows(2).map(|two| two[1].at - two[0].at).collect();
    assert!(places.iter().all(|step| *step == 1024), "{places:?}");
    let pro = bench.heard(SourceId::Pro);
    for (n, pro) in pro.into_iter().enumerate() {
        let share = ((n as f64 - 3.5) / 15.0).clamp(0.0, 1.0);
        assert!((pro - share).abs() < 0.04, "{n}: {pro}, not {share}");
    }
}

/// The computer stood still for longer than the rest of the fade.
#[test]
fn the_sound_has_no_leap_when_a_fade_ends_in_a_stall() {
    let mut bench = Bench::new();
    bench.beats(4);
    let _pro = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beats(5);
    bench.beat(12);
    bench.beats(5);
    let numbers: Vec<_> = bench.seen()[7..12].iter().map(|(n, _)| *n).collect();
    assert_eq!(numbers, [7, 8, 15, 16, 17]);
    assert!(bench.seen()[14..].iter().all(|(_, grey)| grey.abs_diff(180) <= 1));
    let pro = bench.heard(SourceId::Pro);
    assert!(pro.len() >= 25);
    for (n, pro) in pro.into_iter().enumerate() {
        let share = ((n as f64 - 3.5) / 15.0).clamp(0.0, 1.0);
        assert!((pro - share).abs() < 0.04, "{n}: {pro}, not {share}");
    }
}

/// The slots that were missed meanwhile are told only with the next one.
#[test]
fn a_late_wake_up_does_not_end_a_fade() {
    let mut bench = Bench::new();
    bench.beats(4);
    let _pro = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beats(8);
    bench.late_ms = 300;
    bench.beat(0);
    bench.late_ms = 0;
    bench.beat(8);
    bench.beats(5);
    let pro = bench.heard(SourceId::Pro);
    assert!(pro.len() >= 25);
    for (n, pro) in pro.into_iter().enumerate() {
        let share = ((n as f64 - 3.5) / 15.0).clamp(0.0, 1.0);
        assert!((pro - share).abs() < 0.04, "{n}: {pro}, not {share}");
    }
}

#[test]
fn what_is_asked_for_in_a_stall_is_done_after_it() {
    let mut bench = Bench::new();
    bench.beats(4);
    let _pro = bench.ask("program", json!({"source": "pro", "kind": "fade"}));
    bench.beat(8);
    bench.beats(3);
    // The last ones of the stall are made as well, and nothing has changed in them yet.
    let still = [3, 6, 7, 8, 9, 10, 11, 12].map(|n| (n, 60));
    let expected = [&still[..], &[(13, 68), (14, 76), (15, 84)]].concat();
    let seen = bench.seen().split_off(3);
    let is_right =
        seen.iter().zip(&expected).all(|(it, right)| it.0 == right.0 && (it.1 - right.1).abs() <= 1);
    assert!(is_right && seen.len() == expected.len(), "{seen:?}, not {expected:?}");
    for (n, pro) in bench.heard(SourceId::Pro).into_iter().enumerate() {
        let share = ((n as f64 - 11.5) / 15.0).max(0.0);
        assert!((pro - share).abs() < 0.04, "{n}: {pro}, not {share}");
    }
}

/// `dsync` sets the clock of the rig at night.
#[test]
fn the_broadcast_goes_on_when_the_clock_is_set() {
    let mut bench = Bench::new();
    bench.beats(3);
    bench.slot += 6;
    bench.beats(3);
    bench.slot -= 12;
    bench.beats(3);
    let numbers: Vec<_> = bench.seen().into_iter().map(|it| it.0).collect();
    assert_eq!(numbers, (0..9).collect::<Vec<_>>());
    let slots: Vec<_> =
        bench.rig.0.lock().unwrap().sound.iter().map(|it| it.1 as i64 - FIRST as i64).collect();
    assert_eq!(slots, [0, 1, 2, 9, 10, 11, 0, 1, 2]);
    assert!(bench.heard(SourceId::Pre).iter().all(|loud| (loud - 1.0).abs() < 0.02));
}

#[test]
fn a_key_picture_comes_every_two_seconds_and_when_it_is_wanted() {
    let mut bench = Bench::new();
    bench.beats(130);
    bench.queue.open();
    bench.beats(70);
    let keys = |bench: &Bench| -> Vec<_> {
        bench.pictures.iter().filter(|it| it.is_key).map(|it| it.slot as u64 - FIRST).collect()
    };
    assert_eq!(keys(&bench), [0, 60, 120, 130, 190]);
    // Two seconds are over in the time that was missed: the first one that is made after that.
    bench.beat(58);
    bench.beat(0);
    assert_eq!(keys(&bench), [0, 60, 120, 130, 190, 252]);
}

#[test]
fn a_source_without_a_picture_is_black_and_said() {
    let mut bench = Bench::new();
    bench.rig.0.lock().unwrap().dark = vec![SourceId::Pre, SourceId::Post];
    let state = bench.state();
    let state = if state.rev == 0 { bench.state() } else { state };
    let signals: Vec<_> = state.sources.iter().map(|source| source.signal).collect();
    assert_eq!(signals, [Signal::Off, Signal::Ok, Signal::Off, Signal::Ok]);
    assert_eq!(state.broadcast.state, OnAir::Off);
    assert_eq!(bench.seen()[0], (0, 16));
}

#[test]
fn it_says_what_came_from_the_strih() {
    let mut bench = Bench::new();
    assert_eq!(bench.question::<Inputs>(Ask::Inputs).since_ms, 7);
}

#[test]
fn what_goes_out_is_counted() {
    let mut bench = Bench::new();
    let new = bench.outputs();
    // The first slot is not over while it is answered.
    let broadcast = BroadcastSent { width: 128, height: 64, ..BroadcastSent::default() };
    let recording = RecordingWritten::default();
    let nothing = Outputs {
        since_ms: 1_033,
        pictures: PicturesMade::default(),
        seconds: vec![Second { longest_ms: 5, left_out: 1, kbit: 9 }],
        encoding: Some(encoding()),
        broadcast,
        recording,
        ndi: None,
        back: None,
    };
    assert_eq!(new, nothing);
    // The beat after nine missed ones is the only one that leaves pictures out.
    [2, 0, 9, 0].into_iter().for_each(|missed| bench.beat(missed));
    bench.rig.0.lock().unwrap().takes_us = Some(21_500);
    bench.room.send(Some(Room { left: 1, free: Some(5), file: Some(3) })).unwrap();
    bench.beat(0);
    let sent = |bench: &Bench| {
        let pictures = bench.pictures.iter().map(|picture| picture.data.len());
        let sound = bench.sound.iter().map(|sound| sound.data.len());
        pictures.chain(sound).sum::<usize>() as u64
    };
    let before = sent(&bench);
    let now = bench.outputs();
    assert_eq!(now.since_ms, 1_033);
    let pictures =
        PicturesMade { made: 14, late: 8, left_out: 3, left_out_at_ms: Some(1_500), takes_ms: Some(22) };
    assert_eq!(now.pictures, pictures);
    assert_eq!(now.broadcast, BroadcastSent { bytes: before, ..broadcast });
    assert_eq!(now.recording, RecordingWritten { bytes: Some(3), free_bytes: Some(5), left_out: 0 });

    // Both ways are too slow: nobody takes anything out of the recording's, and the broadcast's gets no turn.
    bench.reel.open();
    bench.beats(70);
    let left_out = bench.reel.left_out();
    assert!(left_out > 0, "all of them had a place");
    assert_eq!(bench.outputs().recording.left_out, left_out);
    for slot in 0..100 {
        bench.queue.put(Packet::Picture(st_send::Picture { slot, is_key: false, data: Vec::new() }));
    }
    let left_out = bench.queue.left_out();
    assert!(left_out > 0, "all of them had a place");
    assert_eq!(bench.outputs().broadcast.left_out, left_out);
}

#[test]
fn what_waits_for_the_connection_is_said_as_time() {
    let mut bench = Bench::new();
    bench.beats(2);
    for slot in 0..15 {
        bench.queue.put(Packet::Picture(st_send::Picture { slot, is_key: false, data: Vec::new() }));
    }
    // The test takes all of it after a slot, and the question is answered in one.
    assert_eq!(bench.outputs().broadcast.waits_ms, 500);
    assert_eq!(bench.outputs().broadcast.waits_ms, 0);
}

#[test]
fn an_outage_is_counted_when_something_went_out_before() {
    let mut bench = Bench::new();
    let mut after = |told: Option<(u64, bool)>| {
        bench.tell.send(told).unwrap();
        bench.beat(0);
        bench.outputs().broadcast.outages
    };
    // It took a while until restreamer was there.
    assert_eq!([(1, false), (1, true)].map(|it| after(Some(it))), [0, 0]);
    // Each try after it says it once more.
    assert_eq!([(1, false), (1, false), (1, true), (1, false)].map(|it| after(Some(it))), [1, 1, 1, 2]);
    // Somebody ended that one, and another one does not come about at first.
    assert_eq!([(1, true), (2, false), (2, true)].map(|it| after(Some(it))), [2, 2, 2]);
}

#[test]
fn a_broadcast_is_wanted_and_its_connection_said() {
    let mut bench = Bench::new();
    bench.beats(3);
    assert!(!bench.wanted.has_changed().unwrap(), "nobody asked for one");
    let mut answer = bench.ask("broadcast", json!({"on": true}));
    bench.beat(0);
    assert!(matches!(answer.try_recv().unwrap(), Outcome::Done(_)));
    let run = bench.wanted.borrow_and_update().expect("it is wanted");
    assert_eq!(bench.state().broadcast.state, OnAir::Connecting);
    assert!(!bench.wanted.has_changed().unwrap(), "it is said once");
    for (is_connected, state) in [(true, OnAir::Live), (false, OnAir::Retrying)] {
        bench.tell.send(Some((run, is_connected))).unwrap();
        bench.beat(0);
        assert_eq!(bench.state().broadcast.state, state);
    }
    let _answer = bench.ask("broadcast", json!({"on": false}));
    bench.beat(0);
    assert_eq!(*bench.wanted.borrow_and_update(), None);
}

/// The same bits as the broadcast, and each of the two begins with a key picture when it wants to.
#[test]
fn a_recording_is_wanted_and_its_file_said() {
    let mut bench = Bench::new();
    bench.beats(10);
    assert!(!bench.to_record.has_changed().unwrap(), "nobody asked for one");
    let _answer = bench.ask("recording", json!({"on": true}));
    bench.beat(0);
    let run = bench.to_record.borrow_and_update().expect("it is wanted");
    assert_eq!((bench.state().recording.state, *bench.wanted.borrow()), (Writing::Starting, None));
    bench.reel.open();
    let (pictures, sounds) = (bench.pictures.len(), bench.sound.len());
    bench.beats(5);
    let mut recorded = (Vec::new(), Vec::new());
    while let Some(packet) = bench.reel.take().now_or_never() {
        match packet {
            Packet::Picture(picture) => recorded.0.push(picture),
            Packet::Sound(sound) => recorded.1.push(sound),
        }
    }
    assert_eq!(recorded, (bench.pictures[pictures..].to_vec(), bench.sound[sounds..].to_vec()));
    let keys: Vec<_> =
        bench.pictures.iter().filter(|it| it.is_key).map(|it| it.slot as u64 - FIRST).collect();
    assert_eq!(keys, [0, pictures as u64]);

    for (file, state) in [(Some("a.mkv"), Writing::Writing), (None, Writing::Failed)] {
        bench.tell_file.send(Some((run, file.map(Into::into)))).unwrap();
        bench.beat(0);
        let recording = bench.state().recording;
        assert_eq!((recording.file.as_deref(), recording.state), (file, state));
    }
    let _answer = bench.ask("recording", json!({"on": false}));
    bench.beat(0);
    assert_eq!(*bench.to_record.borrow_and_update(), None);
    let hour = 8_694_000_000;
    for (left, hours) in [(9 * hour, 9), (9 * hour - 1, 8)] {
        bench.room.send(Some(Room { left, free: Some(2 * left), file: None })).unwrap();
        bench.beat(0);
        assert_eq!(bench.state().recording.fits_hours, Some(hours));
    }
    bench.room.send(None).unwrap();
    bench.beat(0);
    assert_eq!(bench.state().recording.fits_hours, None);
    for path in ["/disk/a.mkv", "/disk/b.mkv"] {
        bench.finished.send(Some(path.into())).unwrap();
        bench.beat(0);
        assert_eq!(bench.state().recording.finished.as_deref(), Some(path));
    }
}
