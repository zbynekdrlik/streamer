//! The whole program between a played engine, a played restreamer and a browser. It needs a card that encodes and decodes
//! H.264, and without `--release` it is too slow: `cargo nextest run --release -p st-final --test program`.
//!
//! On a stream computer, which has no cargo, this test runs as a program of its own, with the other one beside it:
//! `STREAMER_FINAL=./streamer-final ./program-… --nocapture`.

#[path = "../../st-send/tests/common/mod.rs"]
mod common;

use std::f64::consts::TAU;
use std::num::NonZeroU32;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread;
use std::time::Duration;

use common::Server;
use grid_source::{Grid, Ticks};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use st_api::SourceId::{Post, Pre};
use st_api::{PROGRAM, SourceId};
use st_beside::back::{Back, Comes};
use st_beside::hear;
use st_beside::written::{Run, Writings, Written, writings};
use st_card::card_compute::Choice;
use st_card::{Both, Held, Shelf};
use st_engine::{Maker, OnCard, Pictures, Shown};
use st_picture::{Picture, Size};
use st_send::{Packet, Queue, Sound, Tags};
use st_sound::Aac;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use wstack_view::message::Message;

const SOON: Duration = Duration::from_secs(20);

/// A key picture comes every second here.
const KEY: i64 = 30;

/// As bright is the picture with this number.
fn grey(number: i64) -> u8 {
    50 + 5 * number.rem_euclid(KEY) as u8
}

struct Program(Child);

/// So that nothing is left of a test that fails.
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Encodes until `ends`, as the engine does: a picture full of noise in 4K and a tone.
fn encode(to: &UnboundedSender<Packet>, config: &watch::Sender<Vec<u8>>, ends: &AtomicBool) {
    let size = Size::new(1920, 1080).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let shelf = Shelf::new(both.card(), size, KEY as usize + 2).unwrap();
    let mut seed = 1_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8 % 32
    };
    let noise: Vec<u8> = (0..1920 * 1080 + 9999).map(|_| noise()).collect();
    let pictures: Vec<Held> = (0..KEY)
        .map(|number| {
            let some = &noise[313 * number as usize..][..1920 * 1080];
            let y: Vec<u8> = some.iter().map(|noise| grey(number) - 16 + noise).collect();
            let c = vec![128; 960 * 1080];
            shelf.keep(&Picture::new(size, &y, &c, &c).unwrap()).unwrap()
        })
        .collect();
    let queue = Arc::new(Queue::default());
    queue.open();
    let queues = [Arc::clone(&queue), Arc::default()];
    let mut maker = OnCard::new(&both, size, 19_000_000, queues.into(), None, None).unwrap();
    let mut aac = Aac::new(320_000, 0).unwrap();
    config.send_replace(aac.config().to_vec());
    let taker = thread::spawn({
        let to = to.clone();
        move || {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            while to.send(runtime.block_on(queue.take())).is_ok() {}
        }
    });
    let mut ticks = Ticks::new(Grid::new(NonZeroU32::new(30).unwrap()));
    for number in 0.. {
        let tick = ticks.wait();
        if ends.load(Ordering::Relaxed) {
            break;
        }
        let mut sources = Pictures([const { None }; SourceId::ALL.len()]);
        sources.0[0] = Some(pictures[(number % KEY) as usize].clone());
        maker.make(number, tick.slot, sources, Shown::only(Pre), Post, number % KEY == 0).unwrap();
        let tone = |n: i64| ((1600 * number + n) as f64 * 1000.0 * TAU / 48_000.0).sin() as f32 / 4.0;
        let tone: Vec<_> = (0..1600).map(|n| [tone(n); 2]).collect();
        for packet in aac.write(&tone) {
            let packet = packet.unwrap();
            let _ = to.send(Packet::Sound(Sound { at: packet.at, data: packet.data }));
        }
    }
    drop(taker);
}

/// The engine's end of the socket: says all that is encoded, and for which broadcast. That one gets it too.
async fn engine(
    mut encoded: UnboundedReceiver<Packet>,
    says: Writings,
    run: watch::Receiver<Option<Run>>,
    air: UnboundedSender<Packet>,
) {
    while let Some(packet) = encoded.recv().await {
        let run = run.borrow().clone();
        if run.is_some() {
            air.send(packet.clone()).unwrap();
        }
        let _ = says.send(Arc::new(Written { run, packet }));
    }
}

/// What goes wrong between the engine and the viewers: the numbers of these pictures.
struct Faults {
    /// The last one that restreamer got.
    last: AtomicI64,
    missing: AtomicI64,
    spoiled: AtomicI64,
    /// It comes half a second later, and so does all that is behind it.
    late: AtomicI64,
}

/// Gives the broadcast back to the one who asks.
async fn restreamer(
    listener: TcpListener,
    mut air: UnboundedReceiver<Packet>,
    config: Vec<u8>,
    faults: Arc<Faults>,
) {
    let mut server = Server::greeted(&listener).await;
    server.accept("live").await;
    server.accept("live/stream-test back").await;
    let mut tags = Tags::new(&config);
    while let Some(mut packet) = air.recv().await {
        if let Packet::Picture(picture) = &mut packet {
            faults.last.store(picture.slot, Ordering::Relaxed);
            if picture.slot == faults.missing.load(Ordering::Relaxed) {
                continue;
            }
            if picture.slot == faults.late.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(500)).await;
            }
            if picture.slot == faults.spoiled.load(Ordering::Relaxed) {
                let middle = picture.data.len() / 2;
                assert!(middle > 2000, "{} bytes", picture.data.len());
                picture.data[middle..][..1000].iter_mut().for_each(|byte| *byte = !*byte | 4);
            }
        }
        for tag in tags.of(&packet) {
            server.give(&tag).await;
        }
    }
}

/// What a browser sees.
#[derive(Clone, Copy, Debug)]
struct Seen {
    slot: i64,
    /// How bright the picture is.
    bright: u8,
    /// How far from that the worst part of it is.
    off: u8,
}

impl Seen {
    fn of(slot: i64, picture: &impl YUVSource) -> Self {
        let (width, height) = (picture.dimensions().0, 1080);
        let (stride, _, _) = picture.strides();
        let parts = (0..height / 40).flat_map(|y| (0..width / 40).map(move |x| (40 * x, 40 * y)));
        let bright = |(left, top): (usize, usize)| {
            let row = |y: usize| &picture.y()[y * stride..][left..left + 40];
            let sum: u32 = (top..top + 40).flat_map(row).map(|bright| u32::from(*bright)).sum();
            (sum / 1600) as u8
        };
        let mut parts: Vec<u8> = parts.map(bright).collect();
        parts.sort_unstable();
        let middle = parts[parts.len() / 2];
        let off = (middle - parts[0]).max(parts[parts.len() - 1] - middle);
        Self { slot, bright: middle, off }
    }

    /// Which picture this is, when it is whole.
    fn number(&self) -> Option<i64> {
        (0..KEY).find(|number| self.off <= 4 && grey(*number).abs_diff(self.bright) <= 2)
    }

    /// Whether nothing is between the two, and both are whole.
    fn goes_on(&self, next: &Self) -> bool {
        let follows = self.number().map(|number| (number + 1) % KEY);
        next.slot == self.slot + 1 && follows.is_some() && next.number() == follows
    }
}

/// Gives all that a browser sees.
async fn look(mut server: UnixStream, sees: UnboundedSender<Seen>) {
    let mut decoder = Decoder::new().unwrap();
    while let Ok(length) = server.read_u32_le().await {
        let mut message = vec![0; length as usize];
        server.read_exact(&mut message).await.unwrap();
        let Message::Picture(head, stream) = Message::decode(&message).unwrap() else { continue };
        assert_eq!((u32::from(head.width), u32::from(head.height)), PROGRAM);
        let picture = decoder.decode(stream).unwrap().expect("a picture for each message");
        let slot = (i128::from(head.grid_ns) * 30 + 500_000_000) / 1_000_000_000;
        if sees.send(Seen::of(slot as i64, &picture)).is_err() {
            return;
        }
    }
}

async fn connected(socket: &std::path::Path) -> UnixStream {
    let connected = async {
        loop {
            match UnixStream::connect(socket).await {
                Ok(connected) => break connected,
                Err(_) => sleep(Duration::from_millis(5)).await,
            }
        }
    };
    timeout(SOON, connected).await.unwrap_or_else(|_| panic!("{} is not there", socket.display()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_gets_what_comes_back_with_its_faults() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let systemd = UnixDatagram::bind(at("systemd.sock")).unwrap();
    let (encoded, packets) = unbounded_channel();
    let (config, mut knows) = watch::channel(Vec::new());
    let ends = Arc::<AtomicBool>::default();
    let encoder = thread::spawn({
        let ends = Arc::clone(&ends);
        move || encode(&encoded, &config, &ends)
    });
    let (wants, run) = watch::channel(None);
    let (air, on_air) = unbounded_channel();
    let says = writings();
    tokio::spawn(st_beside::serve(UnixListener::bind(at("written")).unwrap(), "broadcast", says.clone()));
    tokio::spawn(engine(packets, says, run, air));

    let program = std::env::var("STREAMER_FINAL");
    let mut program = Command::new(program.as_deref().unwrap_or(env!("CARGO_BIN_EXE_streamer-final")));
    for option in ["written", "back", "view"] {
        program.arg(format!("--{option}")).arg(at(option));
    }
    program.arg("--share").arg(folder.path()).env("NOTIFY_SOCKET", at("systemd.sock"));
    let mut program = Program(program.spawn().unwrap());
    let mut back = connected(&at("back")).await;
    let (tells, mut told) = watch::channel(Back::default());
    tokio::spawn(async move {
        while let Some(back) = hear::<Back>(&mut back).await.unwrap() {
            tells.send_replace(back);
        }
    });
    let (sees, mut seen) = unbounded_channel();
    tokio::spawn(look(connected(&at("view")).await, sees));
    // Two seconds without a fault, and what is not so before that.
    let mut whole = async |what: &str| {
        let (mut row, mut faults, mut last) = (0, Vec::new(), None::<Seen>);
        for _ in 0..1000 {
            let next = timeout(SOON, seen.recv()).await.expect("nothing is seen").unwrap();
            if let Some(last) = last.replace(next) {
                let goes_on = last.goes_on(&next);
                row = if goes_on { row + 1 } else { 0 };
                faults.extend((!goes_on).then_some((next.slot - last.slot, next)));
            }
            if row == 2 * KEY {
                return faults;
            }
        }
        panic!("{what}: never two seconds without a fault, {faults:?}");
    };

    whole("from the engine").await;
    let heard = told.borrow_and_update().clone();
    assert_eq!(heard.comes, Comes::FromEngine);
    assert!(heard.since_ms > 1_700_000_000_000 && heard.counts.pictures > 60, "{:?}", heard.counts);
    assert!(heard.sound.len() == 1600 && heard.sound.iter().any(|[left, _]| *left > 0.2), "no tone");
    let mut word = [0; 64];
    let count = systemd.recv(&mut word).unwrap();
    assert_eq!(String::from_utf8_lossy(&word[..count]).trim(), "READY=1");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to = format!("rtmp://{}/live/stream-test", listener.local_addr().unwrap());
    let faults =
        Arc::new(Faults { last: 0.into(), missing: (-1).into(), spoiled: (-1).into(), late: (-1).into() });
    let config = knows.borrow_and_update().clone();
    tokio::spawn(restreamer(listener, on_air, config, Arc::clone(&faults)));
    wants.send_replace(Some(Run { number: 1, to: to.into() }));
    timeout(SOON, told.wait_for(|back| back.comes == Comes::FromRestreamer)).await.expect("no").unwrap();
    whole("from restreamer").await;

    // One after the other, each in the middle between two key pictures.
    let soon = |fault: &AtomicI64| {
        let last = faults.last.load(Ordering::Relaxed);
        fault.store((last / KEY + 1) * KEY + KEY / 2, Ordering::Relaxed);
    };
    let before = told.borrow_and_update().counts;
    soon(&faults.missing);
    let is_told = |it: &Back| it.counts.missing > before.missing && it.counts.damaged > before.damaged;
    let after = timeout(SOON, told.wait_for(is_told)).await.expect("nothing is missing").unwrap().counts;
    let seen = whole("after one that was missing").await;
    println!("one left out: {before:?}, {after:?}, {seen:?}");
    assert!(seen.iter().any(|(slots, _)| *slots == 2), "the one before it does not stay");

    let before = told.borrow_and_update().counts;
    soon(&faults.spoiled);
    let is_told = |it: &Back| it.counts.damaged > before.damaged;
    let after = timeout(SOON, told.wait_for(is_told)).await.expect("nothing is damaged").unwrap().counts;
    let seen = whole("after one that was spoiled").await;
    println!("one spoiled: {before:?}, {after:?}, {seen:?}");
    assert!(seen.iter().any(|(_, seen)| seen.off > 4), "it does not look spoiled");

    let before = told.borrow_and_update().counts;
    soon(&faults.late);
    let is_told = |it: &Back| it.counts.late > before.late && it.counts.silent > before.silent;
    let after = timeout(SOON, told.wait_for(is_told)).await.expect("nothing is late").unwrap().counts;
    let seen = whole("after some that were late").await;
    println!("some late: {before:?}, {after:?}, {seen:?}");
    assert!(seen.iter().any(|(slots, _)| *slots > 2), "the picture does not stand still");

    assert_eq!(program.0.try_wait().unwrap(), None);
    ends.store(true, Ordering::Relaxed);
    encoder.join().unwrap();
}
