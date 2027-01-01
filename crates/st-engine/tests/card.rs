//! The maker of the broadcast on a real card. It needs one that encodes H.264:
//! `cargo nextest run -p st-engine --test card`.

use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use grid_source::Slot;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use st_api::SourceId::{self, Post, Pre, Pro};
use st_beside::sight::sights;
use st_card::card_compute::Choice;
use st_card::card_share::{ShareName, ShareReader};
use st_card::{Both, Held, Shelf};
use st_engine::{Fade, Maker, OnCard, Pictures, Shown};
use st_picture::{Picture, Size};
use st_send::{Packet, Queue};
use tokio::time::timeout;

const NOTHING: Pictures<Option<Held>> = Pictures([const { None }; SourceId::ALL.len()]);

#[tokio::test]
async fn what_is_shown_comes_out_of_the_queue() {
    let size = Size::new(320, 180).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let shelf = Shelf::new(both.card(), size, 2).unwrap();
    let flat = |grey: u8| -> Held {
        let (y, c) = (vec![grey; 320 * 180], vec![128; 160 * 180]);
        shelf.keep(&Picture::new(size, &y, &c, &c).unwrap()).unwrap()
    };
    // POST and TEST have none.
    let sources = Pictures([Some(flat(60)), Some(flat(180)), None, None]);
    let queue = Arc::new(Queue::default());
    queue.open();
    let sights = sights();
    let mut network = sights.subscribe();
    let mut maker = OnCard::new(
        &both,
        size,
        2_000_000,
        [Arc::clone(&queue), Arc::default()].into(),
        None,
        Some(sights.clone()),
    )
    .unwrap();
    let fade = |passed| Some(Fade { to: Pro, passed, all: 4 });
    let shown = [
        (Shown::only(Post), 16),
        (Shown::only(Pre), 60),
        (Shown { first: Pre, fade: fade(1) }, 90),
        (Shown { first: Pre, fade: fade(2) }, 120),
        (Shown { first: Post, fade: fade(2) }, 98),
        (Shown::only(Pro), 180),
    ];
    let greys = shown.each_ref().map(|(_, grey)| *grey);
    for (n, (shown, _)) in shown.into_iter().enumerate() {
        // Slots are as far apart, and the one for the network is drawn between them.
        sleep(Duration::from_millis(33));
        maker.make(700 + n as i64, Slot(50 + n as u64), sources.clone(), shown, Post, n % 4 == 0).unwrap();
        let seen = timeout(Duration::from_secs(20), network.recv()).await.expect("it is left out").unwrap();
        assert_eq!((seen.slot, seen.width, seen.height), (50 + n as i64, 320, 180));
        assert!(seen.pixels[..320 * 180].iter().all(|bright| *bright == greys[n]), "{n}: not {}", greys[n]);
    }
    let mut decoder = Decoder::new().unwrap();
    for (n, grey) in greys.into_iter().enumerate() {
        let Packet::Picture(picture) = queue.take().await else { panic!("nobody made sound") };
        assert_eq!((picture.slot, picture.is_key), (700 + n as i64, n % 4 == 0));
        let decoded = decoder.decode(&picture.data).unwrap().expect("a picture for each packet");
        assert_eq!(decoded.dimensions(), (640, 360));
        let seen = decoded.y()[180 * decoded.strides().0 + 320];
        assert!(seen.abs_diff(grey) <= 2, "{n}: {seen} and not {grey}");
    }
    let takes = maker.takes().expect("nobody has measured them");
    assert!((Duration::from_micros(100)..Duration::from_secs(1)).contains(&takes), "{takes:?}");
}

/// The picture itself is compared in st-card (`--test offer`).
#[test]
fn the_page_has_a_picture_while_somebody_takes_it() {
    let size = Size::new(300, 180).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let folder = tempfile::tempdir().unwrap();
    let name = ShareName::under(folder.path(), "page").unwrap();
    let offer = both.offer(size, &name, None).unwrap();
    let mut maker =
        OnCard::new(&both, size, 2_000_000, <[Arc<Queue>; 2]>::default().into(), Some(offer), None).unwrap();
    maker.make(1, Slot(1), NOTHING, Shown::only(Pre), Post, true).unwrap();
    let seen = ShareReader::connect(&name).unwrap();
    assert_eq!(seen.offered(), 0, "nobody was there for the first one");
    let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64;
    let end = Instant::now() + Duration::from_secs(20);
    for number in 2.. {
        maker.make(number, Slot(1), NOTHING, Shown::only(Pre), Post, false).unwrap();
        if seen.offered() >= 3 {
            break;
        }
        assert!(Instant::now() < end, "only {} pictures", seen.offered());
        sleep(Duration::from_millis(33));
    }
    let due = seen.newest().unwrap().grid_ns;
    assert!((0..30_000_000_000).contains(&(due - before)), "{due} is not a time soon after {before}");
    drop(maker);
    assert!(ShareReader::connect(&name).is_err(), "it goes with the maker");
}

/// The page's pictures are encoded on the same card.
#[test]
fn the_page_gets_nothing_while_the_broadcast_is_behind() {
    let size = Size::new(1920, 1080).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let folder = tempfile::tempdir().unwrap();
    let name = ShareName::under(folder.path(), "page").unwrap();
    let offer = both.offer(size, &name, None).unwrap();
    let mut maker =
        OnCard::new(&both, size, 19_000_000, <[Arc<Queue>; 2]>::default().into(), Some(offer), None).unwrap();
    let seen = ShareReader::connect(&name).unwrap();
    let mut offered = Vec::new();
    for number in 0..12 {
        maker.make(number, Slot(1), NOTHING, Shown::only(Pre), Post, number == 0).unwrap();
        offered.push(seen.offered());
        // After each third one there is time enough to encode them all.
        if number % 3 == 2 {
            sleep(Duration::from_millis(200));
        }
    }
    let expected: Vec<_> = (0..12).map(|number| number / 3 + 1).collect();
    assert_eq!(offered, expected);
}
