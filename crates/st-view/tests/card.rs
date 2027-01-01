//! From the engine's maker of the picture to what a browser gets, with this test in the place of the server. It needs a card that encodes H.264: `cargo nextest run -p st-view --test card`.

use std::io::{ErrorKind, Read};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use grid_source::Slot;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use st_api::SourceId::{self, Post, Pre};
use st_api::{Part, VIEW};
use st_card::card_compute::Choice;
use st_card::card_share::ShareName;
use st_card::{Both, Held, Shelf};
use st_engine::{Maker, OnCard, Pictures, Shown};
use st_picture::{Picture, Size};
use st_send::Queue;
use wstack_view::message::Message;

const SOON: Duration = Duration::from_secs(20);

struct Program(Child);

/// So that nothing is left of a test that fails.
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The next message, as soon as all of it is there.
fn message(socket: &mut UnixStream, rest: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut some = [0; 65_536];
    match socket.read(&mut some) {
        Ok(0) => panic!("the program let go"),
        Ok(n) => rest.extend(&some[..n]),
        Err(e) => assert_eq!(e.kind(), ErrorKind::WouldBlock),
    }
    let end = 4 + u32::from_le_bytes(rest.get(..4)?.try_into().unwrap()) as usize;
    (rest.len() >= end).then(|| rest.drain(..end).skip(4).collect())
}

#[test]
fn a_page_gets_what_goes_out_the_preview_and_the_sources() {
    let folder = tempfile::tempdir().unwrap();
    let name = ShareName::under(folder.path(), "streamer/page").unwrap();
    let size = Size::new(1920, 1080).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let offer = both.offer(size, &name, None).unwrap();
    let mut maker =
        OnCard::new(&both, size, 19_000_000, <[Arc<Queue>; 2]>::default().into(), Some(offer), None).unwrap();
    let shelf = Shelf::new(both.card(), size, 3).unwrap();
    let flat = |grey: u8| -> Held {
        let (y, c) = (vec![grey; 1920 * 1080], vec![128; 960 * 1080]);
        shelf.keep(&Picture::new(size, &y, &c, &c).unwrap()).unwrap()
    };
    // TEST has none.
    let sources = Pictures([Some(flat(60)), Some(flat(120)), Some(flat(180)), None]);

    let socket = folder.path().join("page.sock");
    let mut program = Command::new(env!("CARGO_BIN_EXE_streamer-view"));
    let _program = Program(program.arg(&socket).arg("--share").arg(folder.path()).spawn().unwrap());
    let end = Instant::now() + SOON;
    let mut server = loop {
        match UnixStream::connect(&socket) {
            Ok(server) => break server,
            Err(e) => assert!(Instant::now() < end, "nobody listens: {e}"),
        }
        sleep(Duration::from_millis(20));
    };
    server.set_nonblocking(true).unwrap();

    let (mut rest, mut decoder, mut number, mut seen) = (Vec::new(), Decoder::new().unwrap(), 0, 0);
    while seen < 30 {
        assert!(Instant::now() < end, "only {seen} pictures");
        maker.make(number, Slot(1), sources.clone(), Shown::only(Pre), Post, number == 0).unwrap();
        number += 1;
        while let Some(message) = message(&mut server, &mut rest) {
            let Message::Picture(head, stream) = Message::decode(&message).unwrap() else { continue };
            assert_eq!((head.width, head.height, head.key), (VIEW.0 as u16, VIEW.1 as u16, seen == 0));
            assert!((0..1_000_000_000).contains(&(head.encoded_ns - head.grid_ns)), "{head:?}");
            let picture = decoder.decode(stream).unwrap().expect("a picture for each message");
            let is = |part: Part, grey: u8| {
                let (x, y) = (part.left + part.width / 2, part.top + part.height / 2);
                let found = picture.y()[y as usize * picture.strides().0 + x as usize];
                assert!(found.abs_diff(grey) <= 2, "{seen}: {part:?} is {found} and not {grey}");
            };
            is(Part::PROGRAM, 60);
            is(Part::PREVIEW, 180);
            for (source, grey) in SourceId::ALL.into_iter().zip([60, 120, 180, 16]) {
                is(Part::of(source).unwrap(), grey);
            }
            seen += 1;
        }
        sleep(Duration::from_millis(33));
    }
}
