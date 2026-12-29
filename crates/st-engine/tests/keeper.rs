//! Where the pictures of the strih wait, on the Vulkan that computes on the processor (`mesa-vulkan-drivers`).

use std::io::{self, Write};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use grid_source::{Arrived, Decoded, Grid, Picture, Size as Sent, Slot};
use st_card::card_compute::ash::vk;
use st_card::card_compute::{Card, Choice, Found, Wants};
use st_engine::{Keeper, Need};
use st_picture::Size;

const ROOMS: usize = 3;

#[expect(unsafe_code, reason = "a card is opened by it")]
fn card() -> Arc<Card> {
    let wants = |found: &Found| {
        let family = found.family(vk::QueueFlags::COMPUTE, vk::QueueFlags::empty())?;
        Some(Wants::lanes(family, [1.0]))
    };
    // SAFETY: nothing but a lane is wanted.
    let card = unsafe { Card::open(c"streamer's tests", &Choice::Software, wants) };
    Arc::new(card.expect("Vulkan on the processor (mesa-vulkan-drivers)"))
}

/// One of a grey, into which the marker fits.
fn picture(width: u32, bytes: &[u8]) -> (Sent, Decoded<'_>) {
    let bright = (width * 1080) as usize;
    let [y, c] = [bright, bright / 2].map(|length| &bytes[..length]);
    (Sent { width, height: 1080 }, Decoded::Whole(Picture { y, u: c, v: c }))
}

#[test]
fn a_picture_waits_a_second_time_while_test_is_needed() {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let need = Need::default();
    let size = Size::new(640, 1080).unwrap();
    let mut keeper = Keeper::new(&card(), size, ROOMS, grid, 893, need.clone()).unwrap();
    let bytes = vec![100; 1920 * 1080];
    let first = Slot(53_956_800_000);
    let mut keep = |n: u64, (size, picture): (Sent, Decoded)| {
        keeper.keep(&Arrived { stamp: grid.start_of(first.later(n)), size, picture })
    };

    let before = keep(0, picture(640, &bytes)).unwrap();
    assert!(before.marked.is_none(), "nobody needs it");
    need.tell(first);
    let twin = keep(1, picture(640, &bytes)).unwrap();
    assert!(twin.marked.is_some());

    // The marked ones have rooms of their own, and PRO does not suffer when there is none.
    let marked: Vec<_> = (2..4).map(|n| keep(n, picture(640, &bytes)).unwrap().marked).collect();
    assert!(marked.iter().all(Option::is_some));
    assert!(keep(4, picture(640, &bytes)).unwrap().marked.is_none());
    drop(marked);
    assert!(keep(5, picture(640, &bytes)).unwrap().marked.is_some());

    // Nobody needs it any more, and later somebody does again.
    drop((before, twin));
    assert!(keep(90, picture(640, &bytes)).unwrap().marked.is_none());
    need.tell(first.later(90));
    assert!(keep(91, picture(640, &bytes)).unwrap().marked.is_some());
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// There are thirty of them in a second.
#[test]
fn an_outage_of_the_marker_is_told_once() {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let size = Size::new(640, 1080).unwrap();
    let need = Need::default();
    let mut keeper = Keeper::new(&card(), size, ROOMS, grid, 893, need.clone()).unwrap();
    let bytes = vec![100; 1920 * 1080];
    let first = Slot(53_956_800_000);
    need.tell(first);
    let mut keep = |n: u64| {
        let (size, picture) = picture(640, &bytes);
        keeper.keep(&Arrived { stamp: grid.start_of(first.later(n)), size, picture }).unwrap().marked
    };
    let log = Log::default();
    let to = log.clone();
    let subscriber = tracing_subscriber::fmt().with_writer(move || to.clone()).finish();
    let told = || String::from_utf8(log.0.lock().unwrap().clone()).unwrap().matches("no marker").count();
    tracing::subscriber::with_default(subscriber, || {
        for outage in 1..=2 {
            let waits: Vec<_> = (0..ROOMS as u64).map(|n| keep(n).expect("a room")).collect();
            assert_eq!(told(), outage - 1);
            for n in 3..5 {
                assert!(keep(n).is_none());
                assert_eq!(told(), outage);
            }
            drop(waits);
        }
    });
}

#[test]
fn what_cannot_be_used_is_refused() {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let size = Size::new(640, 1080).unwrap();
    let mut keeper = Keeper::new(&card(), size, ROOMS, grid, 893, Need::default()).unwrap();
    let bytes = vec![100; 1920 * 1080];
    let mut refused = |size, picture| keeper.keep(&Arrived { stamp: 0, size, picture }).err().unwrap();
    let (size, whole) = picture(640, &bytes);
    let Decoded::Whole(planes) = whole else { unreachable!() };
    assert_eq!(refused(size, Decoded::Half(planes)), "only half of it was decoded");
    let (size, larger) = picture(1920, &bytes);
    assert!(refused(size, larger).contains("1920 x 1080 is not of the size of the broadcast"));
}
