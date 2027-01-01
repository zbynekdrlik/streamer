//! A real sender of JPEG XS over the loopback.

use std::collections::HashSet;
use std::convert::Infallible;
use std::net::{SocketAddr, UdpSocket};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use camera_box_jxs::jxs_link::PacketHeader;
use camera_box_jxs::jxs_send::{
    BppMode, JxsHandoff, JxsSender, LinkConfig, Offered, RawFrame, RawLayout, SenderOptions,
};
use dlink::{Config, Place};
use grid_source::{Decoded, Grid, Slot, Ticks};
use st_api::{Signal, SourceId};
use st_engine::{Dante, Line, Live, Need, Pages, Sources, Strih, Timing, Twin};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 64;
/// Slots that a picture has to get here. A computer that is busy with other tests needs them.
const DELAY: u64 = 12;

fn grid() -> Grid {
    Grid::new(NonZeroU32::new(30).unwrap())
}

fn free_port() -> SocketAddr {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap()
}

/// The grey of a slot. It returns after 50 of them.
fn grey(slot: Slot) -> u8 {
    20 + (slot.0 % 50) as u8 * 4
}

fn sender(target: SocketAddr, hold_ms: u32) -> JxsHandoff {
    let link = LinkConfig {
        target: target.to_string(),
        camera_id: 100,
        cores: Vec::new(),
        opts: SenderOptions::new(BppMode::Fixed(4), None).with_resend(hold_ms, 0),
        egress_mark: false,
    };
    JxsSender::start_link(link).unwrap()
}

/// Whether the sender has taken it. One that has too much to do leaves it out.
fn send(sender: &JxsHandoff, slot: Slot) -> bool {
    let y = vec![grey(slot); (WIDTH * HEIGHT) as usize];
    let c = vec![128; y.len() / 2];
    let stride = WIDTH as usize;
    let picture = RawFrame {
        layout: RawLayout::I422,
        width: WIDTH,
        height: HEIGHT,
        planes: [&y, &c, &c],
        strides: [stride, stride / 2, stride / 2],
        timecode_100ns: grid().start_of(slot) as i64,
        emit_fps: 30,
    };
    sender.offer_raw(&picture) == Offered::Taken
}

#[test]
fn the_picture_of_a_slot_is_the_one_that_the_strih_sent_for_it() {
    let listen = free_port();
    let line = Line { from: "strih-test".into(), listen, hold_ms: 20, latency_ms: 400 };
    let keep = |arrived: &grid_source::Arrived| match arrived.picture {
        Decoded::Whole(picture) => Ok::<_, Infallible>((arrived.size, picture.y[0], picture.u.len())),
        Decoded::Half(_) => unreachable!("nobody asked for half of it"),
    };
    let mut strih = Strih::start(line.clone(), grid(), keep).unwrap();
    assert_eq!((strih.signal(), strih.picture(Slot(1))), (Signal::Off, None));
    assert!(Strih::start(line.clone(), grid(), keep).is_err(), "somebody else listens there");

    let short = Line { listen: free_port(), latency_ms: 50, ..line };
    assert!(Strih::start(short, grid(), keep).is_err(), "it waits longer than that");

    let sender = sender(listen, 20);
    let (mut ticks, mut exact) = (Ticks::new(grid()), 0);
    let end = Instant::now() + Duration::from_secs(20);
    while exact < 40 && Instant::now() < end {
        let slot = ticks.wait().slot;
        if let Some((size, y, colour)) = strih.picture(slot.back(DELAY)) {
            assert_eq!((size.width, size.height, colour), (WIDTH, HEIGHT, (WIDTH / 2 * HEIGHT) as usize));
            exact += u32::from(y.abs_diff(grey(slot.back(DELAY))) <= 1);
        }
        send(&sender, slot);
    }
    let input = strih.input();
    assert_eq!(exact, 40, "{input:?}");
    assert_eq!((input.from.as_str(), input.latency_ms), ("strih-test", Some(400)));
    assert!(input.received >= 40 && input.shown >= 40, "{input:?}");
    assert_eq!(input.resends.map(|resends| resends.resend_hold_ms), Some(20));

    // After some seconds it is known how well they are encoded.
    let quality = loop {
        let slot = ticks.wait().slot;
        strih.picture(slot.back(DELAY));
        send(&sender, slot);
        if let Some(quality) = strih.input().quality {
            break quality;
        }
        assert!(Instant::now() < end, "{:?}", strih.input());
    };
    assert_eq!((quality.bits_per_pixel, quality.lowest_in_hour), (4, 4));

    // It stops, and the last picture stays.
    drop(sender);
    let last = loop {
        let picture = strih.picture(ticks.wait().slot.back(DELAY));
        if strih.signal() == Signal::Lost {
            break picture;
        }
        assert!(Instant::now() < end + Duration::from_secs(10), "{:?}", strih.input());
        sleep(Duration::from_millis(1));
    };
    assert!(last.is_some());
    assert!(strih.input().repeated >= 15);
}

/// Passes everything on between a sender and a receiver, both ways, but for the first two parts of the picture with the
/// stamp in `broken`: they never get through, however often they are sent.
fn way(to: SocketAddr, broken: Arc<AtomicU64>) -> SocketAddr {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let here = socket.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut buffer, mut sender) = (vec![0; 65536], None);
        loop {
            let (size, from) = socket.recv_from(&mut buffer).unwrap();
            let datagram = &buffer[..size];
            let target = if from == to {
                sender
            } else {
                sender = Some(from);
                Some(to)
            };
            let lost = PacketHeader::decode(datagram)
                .is_ok_and(|it| it.timecode_100ns == broken.load(Ordering::Relaxed) && it.slice_index < 2);
            if let Some(target) = target.filter(|_| !lost) {
                // A receiver that has ended refuses it.
                let _ = socket.send_to(datagram, target);
            }
        }
    });
    here
}

/// With the times of the stream computers.
#[test]
fn a_picture_that_cannot_be_repaired_costs_none_of_those_behind_it() {
    const LATE: u64 = 27;
    let listen = free_port();
    let line = Line { from: "strih-test".into(), listen, hold_ms: 800, latency_ms: 893 };
    let keep = |arrived: &grid_source::Arrived| Ok::<_, Infallible>(grid().slot_of_stamp(arrived.stamp));
    let mut strih = Strih::start(line, grid(), keep).unwrap();
    let broken = Arc::new(AtomicU64::new(0));
    let sender = sender(way(listen, broken.clone()), 800);
    let mut ticks = Ticks::new(grid());
    // A computer that holds this thread up sends fewer, and only what was sent can come.
    let (mut whole, mut missing, mut seen) = (HashSet::new(), Vec::new(), 0);
    for n in 0..140 {
        let slot = ticks.wait().slot;
        let wanted = slot.back(LATE);
        let got = strih.picture(wanted);
        if whole.contains(&wanted) {
            seen += 1;
            if got != Some(wanted) {
                missing.push(n);
            }
        }
        // The first one as well, because the strih is always met in the middle of a picture.
        let is_broken = n == 0 || n == 70;
        if is_broken {
            broken.store(grid().start_of(slot), Ordering::Relaxed);
        }
        if send(&sender, slot) && !is_broken {
            whole.insert(slot);
        }
    }
    let input = strih.input();
    assert!(input.damaged >= Some(1) && input.resends.is_some_and(|it| it.too_late > 0), "{input:?}");
    assert!(
        seen > 90 && missing.is_empty(),
        "{seen} looked at, not there in the slots {missing:?}, {input:?}"
    );
}

/// PRO and TEST are both the program of the strih, TEST with its marker, and nobody draws the pages.
#[test]
fn the_strih_is_seen_as_pro_and_as_test() {
    let listen = free_port();
    let line = Line { from: "strih-test".into(), listen, hold_ms: 20, latency_ms: 400 };
    let need = Need::default();
    let needed = need.clone();
    let keep = move |arrived: &grid_source::Arrived| {
        let slot = grid().slot_of_stamp(arrived.stamp);
        let marked = needed.is_there(slot).then_some(-(slot.0 as i64));
        Ok::<_, Infallible>(Twin { plain: slot.0 as i64, marked })
    };
    let strih = Strih::start(line, grid(), keep).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
    let timing = Timing { picture_ms: 400, sound_ms: 147 };
    let dante = Dante::start(config, Place::Iface("no-such-net".into()), timing).unwrap();
    let mut live = Live::new(strih, need, dante, Pages::new(400), 5);

    let sender = sender(listen, 20);
    let mut ticks = Ticks::new(grid());
    let (mut slots, mut seen) = (0, 0);
    // Those that came before TEST was needed have no marker.
    let mut unmarked = 0;
    while seen < 30 {
        let slot = ticks.wait().slot;
        let [pre, pro, post, test] = SourceId::ALL.map(|source| live.picture(source, slot.back(DELAY)));
        assert_eq!((pre, post), (None, None));
        assert!(pro.is_none_or(|pro| pro > 0), "PRO never has a marker");
        assert!(test == pro || test == pro.map(|pro| -pro), "{test:?} is not of {pro:?}");
        unmarked += u32::from(test == pro && pro.is_some());
        (slots, seen) = (slots + 1, seen + u32::from(pro.is_some()));
        send(&sender, slot);
        assert!(slots < 600, "nothing comes");
    }
    assert!(unmarked < 25, "{unmarked} pictures of TEST have no marker");
    let [pre, pro, post, test] = SourceId::ALL.map(|source| live.signal(source));
    assert_eq!((pre, post, test), (Signal::Off, Signal::Off, pro));
    // A busy computer can hold one of them up.
    assert!([Signal::Ok, Signal::Late].contains(&pro), "{pro:?}");
    let inputs = live.inputs();
    let (picture, sound) = (inputs.picture.unwrap(), inputs.sound.unwrap());
    // Both asked, and each slot is counted once.
    assert_eq!((inputs.since_ms, picture.shown + picture.repeated), (5, 30));
    assert_eq!((sound.signal, sound.delay_ms), (Signal::Off, 147));
    assert!(SourceId::ALL.iter().all(|source| live.sound(*source, Slot(1)) == [[0.0; 2]; st_sound::PICTURE]));
}
