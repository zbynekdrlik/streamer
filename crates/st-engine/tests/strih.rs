//! A real sender of JPEG XS over the loopback.

use std::convert::Infallible;
use std::net::{SocketAddr, UdpSocket};
use std::num::NonZeroU32;
use std::thread::sleep;
use std::time::{Duration, Instant};

use camera_box_jxs::jxs_send::{
    BppMode, JxsHandoff, JxsSender, LinkConfig, RawFrame, RawLayout, SenderOptions,
};
use grid_source::{Decoded, Grid, Slot, Ticks};
use st_api::Signal;
use st_engine::{Line, Strih};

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

fn sender(target: SocketAddr) -> JxsHandoff {
    let link = LinkConfig {
        target: target.to_string(),
        camera_id: 100,
        cores: Vec::new(),
        opts: SenderOptions::new(BppMode::Fixed(4), None),
        egress_mark: false,
    };
    JxsSender::start_link(link).unwrap()
}

fn send(sender: &JxsHandoff, slot: Slot) {
    let y = vec![grey(slot); (WIDTH * HEIGHT) as usize];
    let c = vec![128; y.len() / 2];
    let stride = WIDTH as usize;
    sender.offer_raw(&RawFrame {
        layout: RawLayout::I422,
        width: WIDTH,
        height: HEIGHT,
        planes: [&y, &c, &c],
        strides: [stride, stride / 2, stride / 2],
        timecode_100ns: grid().start_of(slot) as i64,
        emit_fps: 30,
    });
}

#[test]
fn the_picture_of_a_slot_is_the_one_that_the_strih_sent_for_it() {
    let listen = free_port();
    let line = Line { from: "strih-test".into(), listen, hold_ms: 20, latency_ms: 400 };
    let keep = |arrived: &grid_source::Arrived| match arrived.picture {
        Decoded::Whole(picture) => Ok::<_, Infallible>((arrived.size, picture.y[0], picture.u.len())),
        Decoded::Half(_) => unreachable!("nobody asked for half of it"),
    };
    let strih = Strih::start(line.clone(), grid(), keep).unwrap();
    assert_eq!((strih.signal(), strih.picture(Slot(1))), (Signal::Off, None));
    assert!(Strih::start(line.clone(), grid(), keep).is_err(), "somebody else listens there");

    let short = Line { listen: free_port(), latency_ms: 50, ..line };
    assert!(Strih::start(short, grid(), keep).is_err(), "it waits longer than that");

    let sender = sender(listen);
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
