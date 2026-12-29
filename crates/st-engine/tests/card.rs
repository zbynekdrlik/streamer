//! The maker of the broadcast on a real card. It needs one that encodes H.264:
//! `cargo nextest run -p st-engine --test card`.

use std::sync::Arc;

use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use st_card::card_compute::Choice;
use st_card::{Both, Held, Shelf};
use st_engine::{Fade, Maker, OnCard, Shown};
use st_picture::{Picture, Size};
use st_send::{Packet, Queue};

#[tokio::test]
async fn what_is_shown_comes_out_of_the_queue() {
    let size = Size::new(320, 180).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let shelf = Shelf::new(both.card(), size, 2).unwrap();
    let flat = |grey: u8| -> Held {
        let (y, c) = (vec![grey; 320 * 180], vec![128; 160 * 180]);
        shelf.keep(&Picture::new(size, &y, &c, &c).unwrap()).unwrap()
    };
    let (dark, bright) = (flat(60), flat(180));
    let queue = Arc::new(Queue::default());
    queue.open();
    let mut maker = OnCard::new(&both, size, 2_000_000, Arc::clone(&queue)).unwrap();
    let fade = |passed| Some(Fade { to: Some(bright.clone()), passed, all: 4 });
    let shown = [
        (Shown::only(None), 16),
        (Shown::only(Some(dark.clone())), 60),
        (Shown { first: Some(dark.clone()), fade: fade(1) }, 90),
        (Shown { first: Some(dark), fade: fade(2) }, 120),
        (Shown { first: None, fade: fade(2) }, 98),
        (Shown::only(Some(bright.clone())), 180),
    ];
    let greys = shown.each_ref().map(|(_, grey)| *grey);
    for (n, (shown, _)) in shown.into_iter().enumerate() {
        maker.make(700 + n as i64, shown, n % 4 == 0).unwrap();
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
}
