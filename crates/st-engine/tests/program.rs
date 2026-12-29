//! The whole program with a played strih. It needs a card that encodes H.264, and without `--release` it is too slow:
//! `cargo nextest run --release -p st-engine --test program`.

use std::net::UdpSocket;
use std::num::NonZeroU32;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use camera_box_jxs::jxs_send::{BppMode, JxsSender, LinkConfig, RawFrame, RawLayout, SenderOptions};
use grid_source::{Grid, Ticks};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use serde_json::{Value, json};
use st_api::{Ask, Inputs, Signal, SourceId, StreamerApi};
use st_beside::reel::Message;
use st_beside::{hear, pages, say};
use st_card::card_share::{ShareName, ShareReader};
use st_send::{Packet, Picture};
use tempfile::TempDir;
use tokio::net::UnixStream;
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
        Self { folder: tempfile::tempdir().unwrap(), listen, ends, strih: Some(strih) }
    }

    fn command(&self) -> Command {
        let folder = self.folder.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-engine"));
        command.arg("--out").arg(folder.join("out.sock"));
        command.arg("--pages").arg(folder.join("pages.sock"));
        command.arg("--link").arg(folder.join("engine.sock")).arg("--keep").arg(folder);
        command.args(["--box", "test", "--strih", "strih-test", "--listen", &self.listen]);
        command.args(["--hold-ms", "60", "--latency-ms", "600", "--sound-ms", "147"]);
        command.arg("--share").arg(folder);
        command.args(["--dante", "no-such-net", "--dante-name", "streamer-test"]);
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

    /// What a recording begins with, as soon as the engine is there.
    async fn recorded(&self) -> (Message, Picture) {
        let mut out = self.connected("out.sock").await;
        let begin = timeout(SOON, hear(&mut out)).await.expect("nothing to record").unwrap().unwrap();
        (begin, next_picture(&mut out).await)
    }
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
    let shows = async {
        loop {
            let inputs = link.ask::<Inputs>(Ask::Inputs).await.ok();
            match inputs.and_then(|inputs| inputs.picture) {
                Some(picture) if picture.shown >= 60 => break picture,
                _ => sleep(POLL).await,
            }
        }
    };
    let picture = timeout(SOON, shows).await.expect("it shows nothing");
    let right = ("strih-test", Signal::Ok);
    assert_eq!((picture.from.as_str(), picture.signal), right, "{picture:?}");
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

/// Also when nobody draws it any more.
#[tokio::test]
async fn a_page_goes_out() {
    let rig = Rig::new();
    let _engine = Engine(rig.command().spawn().unwrap());
    let mut drawn = rig.connected("pages.sock").await;
    let planes = [vec![200; 1920 * 1080], vec![128; 1920 * 1080]].concat();
    let picture = pages::Message::Picture { page: pages::Page::Pre, at_ns: 0, planes };
    for message in [picture, pages::Message::Lives { works: [true, false] }] {
        say(&mut drawn, &message).await.unwrap();
    }
    let link = rig.link();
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
    let mut out = rig.connected("out.sock").await;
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
}
