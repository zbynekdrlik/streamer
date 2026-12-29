//! What the card encodes, out of ffmpeg again, and how the encoders end. It needs a card that encodes H.264:
//! `scripts/card_validated.sh --test encoder`. Only the validation layer sees some of the faults.

use std::fs;
use std::process::Command;
use std::thread;
use std::time::Duration;

use st_card::card_compute::Choice;
use st_card::{Both, Encoder, Shelf, Shown};
use st_picture::{Picture, Plan, Program, Share, Size, cpu};

const LIMIT: Duration = Duration::from_secs(20);

/// A picture with slopes and an edge, as a camera has them. `at` moves it.
fn planes(size: Size, at: usize, light: u8) -> [Vec<u8>; 3] {
    let (width, height) = (size.width(), size.height());
    let y = |x: usize, y: usize| {
        let edge = if (x + 4 * at) % 160 < 80 && y % 200 < 100 { 60 } else { 0 };
        light + (x * 60 / width) as u8 + (y * 40 / height) as u8 + edge
    };
    let plane = |width: usize, of: &dyn Fn(usize, usize) -> u8| {
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| of(x, y)).collect()
    };
    let u = |x: usize, _| 100 + (x * 100 / width) as u8;
    let v = |_, y: usize| 160 - (y * 60 / height) as u8;
    [plane(width, &y), plane(width / 2, &u), plane(width / 2, &v)]
}

fn picture(size: Size, [y, u, v]: &[Vec<u8>; 3]) -> Picture<'_> {
    Picture::new(size, y, u, v).unwrap()
}

fn psnr(one: &[u8], other: &[u8]) -> f64 {
    let sum: f64 = one.iter().zip(other).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
    10.0 * (255.0 * 255.0 / (sum / one.len() as f64).max(1e-9)).log10()
}

#[test]
fn a_broadcast_is_what_the_processor_draws() {
    const PICTURES: usize = 40;
    let size = Size::new(1920, 1080).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let (mut encoder, mut encoded) = both.encoder(size, 19_000_000).unwrap();
    let shelf = Shelf::new(both.card(), size, Encoder::HOLDS + 2).unwrap();

    let mut packets = Vec::new();
    let mut take = |least: usize, packets: &mut Vec<_>| {
        while packets.len() < least {
            packets.push(encoded.next(LIMIT).unwrap().expect("a picture in time"));
        }
    };
    let sources = |n| [planes(size, n, 40), planes(size, 2 * n, 80)];
    // It fades from the 10th to the 30th picture.
    let share = |n: usize| (10..30).contains(&n).then(|| Share::of(n as u64 - 10, 20));
    for n in 0..PICTURES {
        let [first, second] = sources(n).map(|planes| shelf.keep(&picture(size, &planes)).unwrap());
        let shown = match share(n) {
            Some(share) => Shown { first, fade: Some((second, share)) },
            None => Shown { first: if n < 10 { first } else { second }, fade: None },
        };
        encoder.make(1000 + n as i64, shown, n == 0 || n == 25).unwrap();
        take(n.saturating_sub(1), &mut packets);
    }
    take(PICTURES, &mut packets);
    let numbers: Vec<_> = packets.iter().map(|packet| packet.grid_ns).collect();
    assert_eq!(numbers, (1000..1000 + PICTURES as i64).collect::<Vec<_>>());
    let keys: Vec<_> = (0..PICTURES).filter(|n| packets[*n].key).collect();
    assert_eq!(keys, [0, 25]);

    let folder = tempfile::tempdir().unwrap();
    let [stream, pictures] = ["stream.h264", "pictures.yuv"].map(|name| folder.path().join(name));
    fs::write(&stream, packets.iter().flat_map(|packet| packet.data.clone()).collect::<Vec<_>>()).unwrap();
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(&stream)
        .args(["-fps_mode", "passthrough", "-pix_fmt", "yuv420p", "-f", "rawvideo"])
        .arg(&pictures)
        .status();
    assert!(decoded.expect("ffmpeg").success());
    let decoded = fs::read(&pictures).unwrap();
    let whole = 3840 * 2160;
    let decoded: Vec<_> = decoded.chunks(whole * 3 / 2).collect();
    assert_eq!(decoded.len(), PICTURES);
    for n in [0, 5, 9, 10, 17, 25, 29, 30, 39] {
        let [first, second] = sources(n);
        let plan = match share(n) {
            Some(share) => Plan { first: picture(size, &first), fade: Some((picture(size, &second), share)) },
            None => Plan { first: picture(size, if n < 10 { &first } else { &second }), fade: None },
        };
        let mut right = Program::of(size);
        cpu::draw(&plan, &mut right).unwrap();
        let (y, colour) = decoded[n].split_at(whole);
        let (u, v) = colour.split_at(whole / 4);
        let [right_u, right_v] =
            [0, 1].map(|first| right.uv().iter().copied().skip(first).step_by(2).collect::<Vec<_>>());
        let found = [psnr(y, right.y()), psnr(u, &right_u), psnr(v, &right_v)];
        println!("{n}: Y {:.1}, U {:.1}, V {:.1} dB", found[0], found[1], found[2]);
        assert!(found.iter().all(|psnr| *psnr > 38.0), "{n}: {found:?}");
    }
}

/// The card has one queue for all of them, as with a broadcast and its small picture for the page.
#[test]
fn two_encoders_at_once() {
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let size = Size::new(1280, 720).unwrap();
    let planes = planes(size, 0, 40);
    let encode = |bits| {
        let (mut encoder, mut encoded) = both.encoder(size, bits).unwrap();
        let shelf = Shelf::new(both.card(), size, 1).unwrap();
        let first = shelf.keep(&picture(size, &planes)).unwrap();
        for n in 0..60 {
            encoder.make(n, Shown { first: first.clone(), fade: None }, n == 0).unwrap();
            assert_eq!(encoded.next(LIMIT).unwrap().expect("a picture in time").grid_ns, n);
        }
    };
    thread::scope(|scope| {
        scope.spawn(|| encode(19_000_000));
        scope.spawn(|| encode(4_000_000));
    });
}

/// The last picture was drawn, and nobody encodes it.
#[test]
fn it_ends_after_a_refusal() {
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let size = Size::new(1920, 1080).unwrap();
    let (mut encoder, mut encoded) = both.encoder(size, 19_000_000).unwrap();
    let shelf = Shelf::new(both.card(), size, 1).unwrap();
    let first = shelf.keep(&picture(size, &planes(size, 0, 40))).unwrap();
    let mut make = |n| encoder.make(n, Shown { first: first.clone(), fade: None }, n == 0);
    for n in 0..4 {
        make(n).unwrap();
    }
    encoded.next(LIMIT).unwrap().expect("a picture in time");
    drop(encoded);
    make(4).unwrap_err();
}
