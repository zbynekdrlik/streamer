//! How long the best card of this computer takes from the sources of a picture to its packet, 30 times a second and in
//! a fade that never ends, which is the most work there is:
//!
//! `cargo run --release -p st-card --example card_time -- [seconds] [bits a second]`

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use st_card::card_compute::Choice;
use st_card::{Both, Encoder, Shelf, Shown};
use st_picture::{Picture, Share, Size};

const EACH: Duration = Duration::from_nanos(1_000_000_000 / 30);
const LIMIT: Duration = Duration::from_secs(2);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let seconds: usize = arguments.next().map_or(Ok(20), |text| text.parse())?;
    let bits: u32 = arguments.next().map_or(Ok(19_000_000), |text| text.parse())?;
    let size = Size::new(1920, 1080)?;
    let both = Both::open(&Choice::Best)?;
    println!("{}", both.card().name());
    let (mut encoder, mut encoded) = both.encoder(size, bits)?;
    let shelf = Shelf::new(both.card(), size, Encoder::HOLDS + 2)?;
    let sources: Vec<_> = (0..16).map(planes).collect();

    let pictures = 30 * seconds;
    let (began, begins) = mpsc::channel::<Instant>();
    let taking = thread::spawn(move || {
        let (mut took, mut bytes) = (Vec::new(), 0);
        for began in begins {
            let packet = encoded.next(LIMIT).expect("the encoder").expect("a packet in time");
            took.push(began.elapsed());
            bytes += packet.data.len();
        }
        (took, bytes)
    });
    let (mut handing, mut kept) = (Vec::new(), Vec::new());
    let start = Instant::now();
    for n in 0..pictures {
        thread::sleep((start + EACH * n as u32).saturating_duration_since(Instant::now()));
        let mut keep = |at: usize| {
            let [y, u, v] = &sources[at % sources.len()];
            let before = Instant::now();
            let held = shelf.keep(&Picture::new(size, y, u, v).expect("planes that fit")).expect("room");
            kept.push(before.elapsed());
            held
        };
        let (first, second) = (keep(n), keep(n + 8));
        let fade = Some((second, Share::of(n as u64 % 59 + 1, 60)));
        let now = Instant::now();
        began.send(now)?;
        encoder.make(n as i64, Shown { first, fade }, n % 60 == 0)?;
        handing.push(now.elapsed());
    }
    drop(began);
    let (took, bytes) = taking.join().map_err(|_| "a packet did not come")?;
    report("a picture copied to its room", kept);
    report("handed to the card", handing);
    let late = took.iter().filter(|took| **took > EACH).count();
    report("from the sources to the packet", took);
    println!(
        "{late} of {pictures} took longer than a slot; {:.1} Mbit/s",
        bytes as f64 * 8e-6 / seconds as f64
    );
    Ok(())
}

fn report(what: &str, mut took: Vec<Duration>) {
    took.sort();
    let at = |part: f64| took[((took.len() - 1) as f64 * part) as usize].as_secs_f64() * 1e3;
    println!("{what}: median {:.1} ms, 99 % {:.1} ms, longest {:.1} ms", at(0.5), at(0.99), at(1.0));
}

/// A picture with slopes, edges and some noise, which moves with `at`.
fn planes(at: usize) -> [Vec<u8>; 3] {
    let mut noise = at as u32 + 1;
    let mut plane = |width: usize, low: usize| -> Vec<u8> {
        let mut sample = |x: usize, y: usize| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let edge = if (x + 6 * at) % 160 < 80 && y % 200 < 100 { 50 } else { 0 };
            (low + x * 60 / width + y * 40 / 1080 + edge) as u8 + (noise >> 29) as u8
        };
        (0..1080).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| sample(x, y)).collect()
    };
    [plane(1920, 30), plane(960, 60), plane(960, 60)]
}
