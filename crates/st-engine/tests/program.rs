//! The whole program with a played strih. It needs a card that encodes H.264, and without `--release` it is too slow:
//! `cargo nextest run --release -p st-engine --test program`.

#[path = "../../st-send/tests/common/mod.rs"]
mod restreamer;

use std::f64::consts::TAU;
use std::fs::File;
use std::net::UdpSocket;
use std::num::NonZeroU32;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

use burn_geom::code::Payload;
use camera_box_jxs::jxs_send::{BppMode, JxsSender, LinkConfig, RawFrame, RawLayout, SenderOptions};
use grid_source::{Grid, Ticks};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use restreamer::Server;
use rqrr::PreparedImage;
use serde_json::{Value, json};
use st_api::{Ask, Inputs, OnAir, PictureInput, Signal, SourceId, StreamerApi};
use st_beside::pages::{self, Page, Wants};
use st_beside::reel::Message;
use st_beside::sight::Seen;
use st_beside::sound::Heard;
use st_beside::written::Written;
use st_beside::{hear, say};
use st_card::card_share::{ShareName, ShareReader};
use st_send::{Kind, Packet, Picture};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::Packet as Sent;
use symphonia_core::units::Timestamp;
use tempfile::TempDir;
use tokio::net::{TcpListener, UnixStream};
use tokio::time::{sleep, timeout};
use wstack_state::{Link, Outcome};

const SOON: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

struct Engine(Child);

/// So that nothing is left of a test that fails.
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sends a grey picture in full size to `target` until `ends`.
fn strih(target: String, ends: &AtomicBool) {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let opts = SenderOptions::new(BppMode::Fixed(4), None);
    let link = LinkConfig { target, camera_id: 100, cores: Vec::new(), opts, egress_mark: false };
    let sender = JxsSender::start_link(link).unwrap();
    let mut ticks = Ticks::new(grid);
    let (y, c) = (vec![120; 1920 * 1080], vec![128; 960 * 1080]);
    while !ends.load(Ordering::Relaxed) {
        sender.offer_raw(&RawFrame {
            layout: RawLayout::I422,
            width: 1920,
            height: 1080,
            planes: [&y, &c, &c],
            strides: [1920, 960, 960],
            timecode_100ns: grid.start_of(ticks.wait().slot) as i64,
            emit_fps: 30,
        });
    }
}

/// The engine with a strih that is played.
struct Rig {
    folder: TempDir,
    listen: String,
    restreamer: TcpListener,
    ends: Arc<AtomicBool>,
    strih: Option<JoinHandle<()>>,
}

impl Rig {
    fn new() -> Self {
        let listen = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
        let ends = Arc::<AtomicBool>::default();
        let strih = thread::spawn({
            let (listen, ends) = (listen.clone(), Arc::clone(&ends));
            move || strih(listen, &ends)
        });
        let restreamer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        restreamer.set_nonblocking(true).unwrap();
        let restreamer = TcpListener::from_std(restreamer).unwrap();
        Self { folder: tempfile::tempdir().unwrap(), listen, restreamer, ends, strih: Some(strih) }
    }

    fn command(&self) -> Command {
        let folder = self.folder.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-engine"));
        command.arg("--out").arg(folder.join("out.sock"));
        command.arg("--pages").arg(folder.join("pages.sock"));
        command.arg("--sounds").arg(folder.join("sounds.sock"));
        command.arg("--sights").arg(folder.join("sights.sock"));
        command.arg("--written").arg(folder.join("written.sock"));
        command.arg("--link").arg(folder.join("engine.sock")).arg("--keep").arg(folder);
        command.args(["--box", "test", "--strih", "strih-test", "--listen", &self.listen]);
        let restreamer = self.restreamer.local_addr().unwrap();
        command.arg("--restreamer").arg(format!("rtmp://{restreamer}/live/stream-test"));
        command.args(["--hold-ms", "60", "--latency-ms", "600", "--sound-ms", "147"]);
        command.arg("--share").arg(folder);
        command.args(["--dante", "no-such-net", "--dante-name", "streamer-test"]);
        command.args(["--pre", "http://a/", "--keep-free-gb", "7"]);
        command
    }

    fn link(&self) -> Link<StreamerApi> {
        Link::to(self.folder.path().join("engine.sock"))
    }

    /// As from the page.
    async fn done(&self, command: Value) {
        let command = serde_json::from_value(command).unwrap();
        let done = self.link().command_of(Some("page".into()), command).await;
        assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    }

    /// The engine's end of one of its sockets, as soon as it is there.
    async fn connected(&self, socket: &str) -> UnixStream {
        let connected = async {
            loop {
                match UnixStream::connect(self.folder.path().join(socket)).await {
                    Ok(connected) => break connected,
                    Err(_) => sleep(Duration::from_millis(5)).await,
                }
            }
        };
        timeout(SOON, connected).await.expect("it is not there")
    }

    /// The end of `streamer-out`, which hears first how much of the disk stays free.
    async fn out(&self) -> UnixStream {
        let mut out = self.connected("out.sock").await;
        assert_eq!(hear(&mut out).await.unwrap(), Some(Message::Free(7_000_000_000)));
        out
    }

    /// What a recording begins with, as soon as the engine is there.
    async fn recorded(&self) -> (Message, Picture) {
        let mut out = self.out().await;
        let begin = timeout(SOON, hear(&mut out)).await.expect("nothing to record").unwrap().unwrap();
        (begin, next_picture(&mut out).await)
    }
}

/// Where a page looks like this from `at_ns` on.
fn grey(page: Page, at_ns: i64, level: u8) -> pages::Message {
    let planes = [vec![level; 1920 * 1080], vec![128; 1920 * 1080]].concat();
    pages::Message::Picture { page, at_ns, planes }
}

/// The next picture of a recording. There is sound between them, and it can also come first.
async fn next_picture(out: &mut UnixStream) -> Picture {
    let next = async {
        while let Some(message) = hear(out).await.unwrap() {
            if let Message::Packet(Packet::Picture(picture)) = message {
                return picture;
            }
        }
        panic!("it hung up");
    };
    timeout(SOON, next).await.expect("no picture to record")
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        let _ = self.strih.take().map(JoinHandle::join);
    }
}

#[tokio::test]
async fn it_runs_until_it_is_asked_to_end() {
    let rig = Rig::new();
    let words = rig.folder.path().join("systemd.sock");
    let systemd = UnixDatagram::bind(&words).unwrap();
    let began = Instant::now();
    let mut engine = Engine(rig.command().env("NOTIFY_SOCKET", words).spawn().unwrap());
    let link = rig.link();
    let mut last = None;
    let shows = async {
        // A computer with a lot to do is late with a picture now and then.
        while !last.as_ref().is_some_and(|it: &PictureInput| it.shown >= 60 && it.signal == Signal::Ok) {
            sleep(POLL).await;
            last = link.ask::<Inputs>(Ask::Inputs).await.ok().and_then(|inputs| inputs.picture);
        }
    };
    let is_shown = timeout(SOON, shows).await.is_ok();
    assert!(is_shown, "{last:?}");
    assert_eq!(last.unwrap().from, "strih-test");
    let page = ShareReader::connect(&ShareName::under(rig.folder.path(), "streamer/page").unwrap()).unwrap();
    rig.done(json!({"name": "program", "args": {"source": "test", "kind": "fade"}})).await;
    let state = link.watch().await.unwrap().state;
    assert_eq!((state.program, state.box_name.as_str()), (SourceId::Test, "test"));

    rig.done(json!({"name": "recording", "args": {"on": true}})).await;
    let (begin, picture) = rig.recorded().await;
    assert!(matches!(&begin, Message::Begin { config, .. } if !config.is_empty()), "{begin:?}");
    assert!(picture.is_key && picture.data.len() > 1000, "{} bytes", picture.data.len());

    assert!(page.offered() > 0, "the page has no picture");
    assert_eq!(engine.0.try_wait().unwrap(), None);
    let asked = Command::new("kill").arg(engine.0.id().to_string()).status().unwrap();
    assert!(asked.success() && engine.0.wait().unwrap().success());
    let seconds = began.elapsed().as_secs_f64().ceil() as usize;
    systemd.set_nonblocking(true).unwrap();
    let mut word = [0; 64];
    let words = std::iter::from_fn(|| systemd.recv(&mut word).ok().map(|n| word[..n].to_vec()));
    let words: Vec<_> = words.map(|word| String::from_utf8(word).unwrap().trim().to_owned()).collect();
    assert_eq!(words[0], "READY=1");
    assert!(words[1..].iter().all(|word| word == "WATCHDOG=1"), "{words:?}");
    assert!((2..=seconds).contains(&words.len()), "{} words in {seconds} s", words.len());
}

/// What was on goes on by itself, and soon.
#[tokio::test]
async fn after_a_crash_it_goes_on() {
    let rig = Rig::new();
    let mut engine = Engine(rig.command().spawn().unwrap());
    let link = rig.link();
    let is_there = async {
        while link.watch().await.is_err() {
            sleep(POLL).await
        }
    };
    timeout(SOON, is_there).await.expect("it does not start");
    rig.done(json!({"name": "program", "args": {"source": "test", "kind": "cut"}})).await;
    rig.done(json!({"name": "recording", "args": {"on": true}})).await;
    let (first, before) = rig.recorded().await;
    // What is wanted gets to the disk on a thread of its own.
    sleep(Duration::from_secs(1)).await;
    let before = (first, before.slot);

    engine.0.kill().unwrap();
    engine.0.wait().unwrap();
    let crash = Instant::now();
    let _engine = Engine(rig.command().spawn().unwrap());
    let (first, picture) = rig.recorded().await;
    let took = crash.elapsed();
    println!("the first picture comes {} ms after the crash", took.as_millis());
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert_eq!(first, before.0, "the same recording");
    assert!(picture.is_key && picture.slot > before.1);
    let state = rig.link().watch().await.unwrap().state;
    assert_eq!((state.program, state.recording.on), (SourceId::Test, true));
}

/// To restreamer, and after a crash it goes on by itself.
#[tokio::test]
async fn the_broadcast_goes_out() {
    let rig = Rig::new();
    let mut engine = Engine(rig.command().spawn().unwrap());
    let link = rig.link();
    let on_air = async |wanted| {
        let is_so = async {
            while !link.watch().await.is_ok_and(|now| now.state.broadcast.state == wanted) {
                sleep(POLL).await;
            }
        };
        timeout(SOON, is_so).await.unwrap_or_else(|_| panic!("it is not {wanted:?}"));
    };
    on_air(OnAir::Off).await;
    let to = link.watch().await.unwrap().state.broadcast.to.clone();
    assert_eq!(to, Some(rig.restreamer.local_addr().unwrap().to_string()), "without its key");
    rig.done(json!({"name": "program", "args": {"source": "test", "kind": "cut"}})).await;
    rig.done(json!({"name": "broadcast", "args": {"on": true}})).await;
    let mut server = timeout(SOON, Server::of(&rig.restreamer)).await.expect("it does not connect");
    let first = [server.tag().await.unwrap(), server.tag().await.unwrap()];
    assert_eq!(
        first.map(|tag| (tag.kind, tag.ms, tag.body[1])),
        [(Kind::Picture, 0, 0), (Kind::Sound, 0, 0)]
    );
    let (mut pictures, mut sound) = (Vec::new(), Vec::new());
    while pictures.len() < 90 {
        let tag = server.tag().await.unwrap();
        match tag.kind {
            Kind::Picture => pictures.push(tag),
            Kind::Sound => sound.push(tag.ms),
        }
    }
    // A computer with a lot to do leaves a picture out now and then, and its time as well.
    let times: Vec<_> = pictures.iter().map(|tag| tag.ms).collect();
    assert!(times[0] == 0 && times.windows(2).all(|two| two[1] - two[0] >= 33), "{times:?}");
    assert!(pictures[0].body[0] == 0x17 && pictures[0].body.len() > 1000);
    assert!(sound[0] < 22 && sound.windows(2).all(|two| (21..=22).contains(&(two[1] - two[0]))), "{sound:?}");
    let apart = i64::from(*times.last().unwrap()) - i64::from(*sound.last().unwrap());
    println!("the picture is {apart} ms after the sound on the line");
    on_air(OnAir::Live).await;

    // What is wanted gets to the disk on a thread of its own.
    sleep(Duration::from_secs(1)).await;
    engine.0.kill().unwrap();
    engine.0.wait().unwrap();
    let crash = Instant::now();
    let _engine = Engine(rig.command().spawn().unwrap());
    let mut server = timeout(SOON, Server::of(&rig.restreamer)).await.expect("it does not connect again");
    server.tag().await.unwrap();
    let took = crash.elapsed();
    println!("the broadcast goes on {} ms after the crash", took.as_millis());
    assert!(took < Duration::from_secs(5), "{took:?}");
    on_air(OnAir::Live).await;

    rig.done(json!({"name": "broadcast", "args": {"on": false}})).await;
    while server.tag().await.is_some() {}
    on_air(OnAir::Off).await;
}

/// Also when nobody draws it any more.
#[tokio::test]
async fn a_page_goes_out() {
    let rig = Rig::new();
    let _engine = Engine(rig.command().spawn().unwrap());
    let mut drawn = rig.connected("pages.sock").await;
    let wants =
        |post: &str, reloads| Some(Wants { addresses: ["http://a/".into(), post.to_owned()], reloads });
    let mut next = async || timeout(SOON, hear::<Wants>(&mut drawn)).await.expect("nothing is said").unwrap();
    assert_eq!(next().await, wants("", [0, 0]));
    rig.done(json!({"name": "settings", "args": {"post": "http://b/", "soundMs": 300}})).await;
    assert_eq!(next().await, wants("http://b/", [0, 0]));
    rig.done(json!({"name": "reload", "args": {"source": "pre"}})).await;
    assert_eq!(next().await, wants("http://b/", [1, 0]));
    for message in [grey(Page::Pre, 0, 200), pages::Message::Lives { works: [true, false] }] {
        say(&mut drawn, &message).await.unwrap();
    }
    let link = rig.link();
    assert_eq!(link.ask::<Inputs>(Ask::Inputs).await.unwrap().sound.unwrap().delay_ms, 300);
    let becomes = async |wanted| {
        let becomes = async {
            while link.watch().await.unwrap().state.sources[0].signal != wanted {
                sleep(POLL).await;
            }
        };
        timeout(SOON, becomes).await.unwrap_or_else(|_| panic!("PRE is not {wanted:?}"));
    };
    becomes(Signal::Ok).await;
    if link.watch().await.unwrap().state.program != SourceId::Pre {
        rig.done(json!({"name": "program", "args": {"source": "pre", "kind": "cut"}})).await;
    }
    rig.done(json!({"name": "recording", "args": {"on": true}})).await;

    drop(drawn);
    becomes(Signal::Lost).await;
    let mut out = rig.out().await;
    let begin = hear(&mut out).await.unwrap();
    assert!(matches!(begin, Some(Message::Begin { .. })), "{begin:?}");
    let mut decoder = Decoder::new().unwrap();
    for n in 0..5 {
        let packet = next_picture(&mut out).await;
        let picture = decoder.decode(&packet.data).unwrap().expect("a picture for each packet");
        assert_eq!(picture.dimensions(), (3840, 2160));
        let seen = picture.y()[1080 * picture.strides().0 + 1920];
        assert!(seen.abs_diff(200) <= 2, "{n}: {seen}");
    }
    rig.done(json!({"name": "settings", "args": {"pre": ""}})).await;
    becomes(Signal::Off).await;
}

/// Its picture and its sound go out with the slot of their time, and a flood of them takes nothing from the strih.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_goes_out_at_its_time() {
    let rig = Rig::new();
    let log = rig.folder.path().join("log");
    let engine = rig.command().stdout(File::create(&log).unwrap()).spawn().unwrap();
    let _engine = Engine(engine);
    let mut drawn = rig.connected("pages.sock").await;
    let now = || UNIX_EPOCH.elapsed().unwrap().as_nanos() as i64;
    say(&mut drawn, &pages::Message::Lives { works: [true; 2] }).await.unwrap();
    for n in 0..60 {
        for page in [Page::Pre, Page::Post] {
            say(&mut drawn, &grey(page, now() + n, 50)).await.unwrap();
        }
    }
    rig.done(json!({"name": "program", "args": {"source": "pre", "kind": "cut"}})).await;
    rig.done(json!({"name": "recording", "args": {"on": true}})).await;
    let mut out = rig.out().await;
    let begin = timeout(SOON, hear(&mut out)).await.unwrap().unwrap();
    let Some(Message::Begin { config, .. }) = begin else { panic!("{begin:?}") };

    // Beside the rest: whoever is slow misses pieces.
    let mut sounds = rig.connected("sounds.sock").await;
    let tone_heard = tokio::spawn(async move {
        while let Some(Heard { slot, program, preview }) = hear(&mut sounds).await.unwrap() {
            assert!(program.len() == 1600 && preview == [[0.0; 2]; 1600], "PRO has no sound here");
            if program.iter().any(|[left, _]| *left != 0.0) {
                return slot;
            }
        }
        panic!("it hung up");
    });

    // And who sends it over the network.
    let mut sights = rig.connected("sights.sock").await;
    let light_seen = tokio::spawn(async move {
        while let Some(Seen { slot, width, height, pixels }) = hear(&mut sights).await.unwrap() {
            assert_eq!((width, height), (1920, 1080));
            if pixels[0] == 200 {
                return slot;
            }
        }
        panic!("it hung up");
    });

    // And who shows what goes out.
    let mut written = rig.connected("written.sock").await;
    let Some(Written { run, .. }) = timeout(SOON, hear(&mut written)).await.unwrap().unwrap() else {
        panic!("it hung up")
    };
    assert_eq!(run, None, "nothing is broadcast");

    // The begin of a slot, so that it is clear which one is the nearest.
    let slot = now() / 1_000_000 * 3 / 100 + 15;
    let at_ns = slot * 100_000_000 / 3;
    let tone = (0..24_000).map(|n| [(0.5 * (TAU * f64::from(n) / 48.0).sin()) as f32; 2]);
    let sound = pages::Message::Sound { page: Page::Pre, at_ns, frames: tone.collect() };
    for message in [grey(Page::Pre, at_ns, 200), sound] {
        say(&mut drawn, &message).await.unwrap();
    }
    // The picture of a slot is made 600 ms after it, and the page goes out 100 ms after its time. Whoever takes it live is
    // told of the slot in which it goes out.
    let (expected, live) = (slot - 15, slot + 3);

    let (mut decoder, mut dark, mut bright) = (Decoder::new().unwrap(), None, None);
    let (mut listener, mut loud) = (listener(&config), None);
    while bright.is_none() || loud.is_none() {
        match timeout(SOON, hear(&mut out)).await.expect("nothing comes").unwrap() {
            Some(Message::Packet(Packet::Picture(picture))) => {
                let seen = decoder.decode(&picture.data).unwrap().expect("a picture for each packet").y()[0];
                assert!(seen.abs_diff(50) <= 2 || seen.abs_diff(200) <= 2, "{seen}");
                match seen > 100 {
                    true => bright = bright.or(Some(picture.slot)),
                    false => dark = Some(picture.slot),
                }
            }
            Some(Message::Packet(Packet::Sound(sound))) => {
                let sent = Sent::new(0, Timestamp::ZERO, symphonia_core::units::Duration::ZERO, sound.data);
                let mut samples = Vec::<f32>::new();
                listener.decode(&sent).unwrap().copy_to_vec_interleaved(&mut samples);
                let first = samples.iter().step_by(2).position(|sample| sample.abs() > 0.25);
                loud = loud.or(first.map(|first| sound.at + first as i64));
            }
            other => panic!("{other:?}"),
        }
    }
    // A computer with a lot to do leaves a picture out now and then, and then the next one is the first.
    assert!(
        dark < Some(expected) && Some(expected) <= bright,
        "{expected} is not between {dark:?} and {bright:?}"
    );
    let late = loud.unwrap() - expected * 1600;
    assert!((-240..240).contains(&late), "the tone comes {late} samples after the picture");
    assert_eq!(timeout(SOON, tone_heard).await.expect("no tone").unwrap(), live);
    assert_eq!(timeout(SOON, light_seen).await.expect("it stays dark").unwrap(), live);
    let log = std::fs::read_to_string(log).unwrap();
    assert!(!log.contains("cannot be"), "{log}");
}

/// The number in the marker of a picture in 4K, if it has one.
fn number(y: &[u8], stride: usize) -> Option<u32> {
    const SIDE: usize = 720;
    let at = |x: usize, y: usize| (2160 - SIDE + y) * stride + 3840 - SIDE + x;
    let mut corner = PreparedImage::prepare_from_greyscale(SIDE, SIDE, |x, row| y[at(x, row)]);
    let code = corner.detect_grids().first()?.decode().unwrap().1;
    let Payload { run_id, frame_id, .. } = Payload::decode(&code).unwrap();
    assert_eq!(run_id, 911_004);
    Some(frame_id)
}

/// The rig test finds a picture that was lost by the numbers.
#[tokio::test(flavor = "multi_thread")]
async fn test_has_a_number_in_each_picture_and_pro_has_none() {
    let rig = Rig::new();
    let log = rig.folder.path().join("log");
    let _engine = Engine(rig.command().stdout(File::create(&log).unwrap()).spawn().unwrap());
    let mut out = rig.out().await;
    rig.done(json!({"name": "program", "args": {"source": "pro", "kind": "cut"}})).await;
    rig.done(json!({"name": "preview", "args": {"source": "test"}})).await;
    // For the first pictures of TEST that go out with it.
    sleep(Duration::from_secs(3)).await;
    rig.done(json!({"name": "program", "args": {"source": "test", "kind": "cut"}})).await;
    rig.done(json!({"name": "recording", "args": {"on": true}})).await;
    let begin = timeout(SOON, hear(&mut out)).await.expect("nothing to record").unwrap();
    assert!(matches!(begin, Some(Message::Begin { .. })), "{begin:?}");

    let mut packets = Vec::new();
    for n in 0..90 {
        if n == 60 {
            rig.done(json!({"name": "program", "args": {"source": "pro", "kind": "cut"}})).await;
        }
        packets.push(next_picture(&mut out).await);
    }
    // To decode them takes longer than to make them.
    let mut decoder = Decoder::new().unwrap();
    let numbers = packets.iter().map(|packet| {
        let picture = decoder.decode(&packet.data).unwrap().expect("a picture for each packet");
        Some((packet.slot, i64::from(number(picture.y(), picture.strides().0)?)))
    });
    let numbers: Vec<_> = numbers.collect();
    let marked: Vec<_> = numbers.iter().map_while(|it| *it).collect();
    assert!((60..90).contains(&marked.len()), "{numbers:?}");
    assert!(numbers[marked.len()..].iter().all(Option::is_none), "{numbers:?}");
    // Both count the slots, from different ones. When the strih of this test is late, its last picture goes out again.
    let apart = marked.iter().map(|(slot, number)| number - slot).max().unwrap();
    let is_right = |two: &[(i64, i64)]| two[1].1 == two[1].0 + apart || two[1].1 == two[0].1;
    assert!(marked.windows(2).all(is_right), "{numbers:?}");
    let log = std::fs::read_to_string(log).unwrap();
    assert!(!log.contains("no marker"), "{log}");
}

/// Somebody can put TEST into the preview while PRO is recorded, and that must not cost PRO a picture.
#[tokio::test(flavor = "multi_thread")]
async fn test_comes_and_goes_and_no_picture_is_lost() {
    let rig = Rig::new();
    let log = rig.folder.path().join("log");
    let _engine = Engine(rig.command().stdout(File::create(&log).unwrap()).spawn().unwrap());
    let mut out = rig.out().await;
    rig.done(json!({"name": "program", "args": {"source": "pro", "kind": "cut"}})).await;
    rig.done(json!({"name": "recording", "args": {"on": true}})).await;
    tokio::spawn(async move { while let Ok(Some(_)) = hear::<Message>(&mut out).await {} });
    sleep(Duration::from_secs(3)).await;
    let lost = || std::fs::read_to_string(&log).unwrap().matches("pictures were left out").count();
    let before = lost();
    // For three seconds after TEST they are still made, and the last one waits almost another one for its turn.
    for (source, seconds) in [("test", 2), ("post", 5)] {
        rig.done(json!({"name": "preview", "args": {"source": source}})).await;
        sleep(Duration::from_secs(seconds)).await;
    }
    assert_eq!(lost(), before, "{}", std::fs::read_to_string(&log).unwrap());
}

fn listener(config: &[u8]) -> AacDecoder {
    let mut how = AudioCodecParameters::new();
    how.for_codec(CODEC_ID_AAC).with_extra_data(config.into());
    AacDecoder::try_new(&how, &AudioDecoderOptions::default()).unwrap()
}
