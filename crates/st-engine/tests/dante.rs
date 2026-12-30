//! Two real Dante devices on this computer: that of streamer, and one of a computer that mixes.

use std::net::Ipv4Addr;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use dlink::tape::{RATE, Tape, Taped, place};
use dlink::{Config, Place, Ports};
use grid_source::{Grid, Slot, Ticks};
use st_api::Signal;
use st_engine::{Dante, Timing, device};

const NETWORK: u32 = 96_000;
const TIMING: Timing = Timing { picture_ms: 893, sound_ms: 147 };
const HERE: Place = Place::Ip(Ipv4Addr::LOCALHOST);
/// How long the ramp is that says to each sample its place.
const RAMP: u64 = RATE as u64;

fn streamer(folder: &Path) -> Dante {
    let hears = ["STREAM L@mix-test", "STREAM R@mix-test"].map(|it| it.parse().unwrap());
    let device = device("streamer-test".into(), folder.join("streamer.toml"), NETWORK, &hears);
    let sends = ["PGM L", "PGM R"].map(String::from).into();
    // The clock of this computer, as nobody here gives one for the network.
    Dante::start(device.test_clock_ppm(0.0), HERE, TIMING, sends).unwrap()
}

/// What it hears goes on the first tape, and it sends the second one.
fn mixes(folder: &Path, hears: &Arc<Tape>, sends: &Arc<Tape>) -> Taped {
    let config = Config::new("mix-test", folder.join("mix.toml"))
        .rx(["L", "R"])
        .tx(["STREAM L", "STREAM R"])
        .network_rate(NETWORK)
        // As streamer's. Another one would be made to fit in whole blocks.
        .network_latency_ns(1_000_000)
        .receive_buffer_ns(22_041_666)
        .ports(Ports { arc: 4441, cmc: 8801, flows: 4456 })
        .process_id(1)
        .subscribe(1, "PGM L", "streamer-test")
        .subscribe(2, "PGM R", "streamer-test")
        .test_clock_ppm(0.0);
    Taped::start_both(config, HERE, Arc::clone(hears), Arc::clone(sends)).unwrap()
}

fn now() -> u64 {
    place(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as i64)
}

/// How many places the ramp has come late, by what is in the middle of the last half second. None while it is not whole.
fn late(tape: &Tape) -> Option<f64> {
    let count = RATE as usize / 10;
    let from = now() - 3 * count as u64;
    let mut lates: Vec<f64> = (from..)
        .zip(tape.read(from, count))
        // The right one goes the other way round. Near its jump the filter bends the ramp.
        .filter(|(_, [left, right])| (0.01..0.45).contains(&left.abs()) && (left + right).abs() < 1e-3)
        .map(|(place, [left, _])| {
            ((place % RAMP) as f64 - (f64::from(left) + 0.5) * RAMP as f64).rem_euclid(RAMP as f64)
        })
        .collect();
    lates.sort_by(f64::total_cmp);
    let is_whole = lates.len() == count && lates[count - 1] - lates[0] < 2.0;
    is_whole.then(|| lates[count / 2])
}

/// The sound of a service comes from the mixer, goes out with its picture, and the mixer hears it again.
#[test]
fn whoever_mixes_hears_the_program_again_at_its_time() {
    let folder = tempfile::tempdir().unwrap();
    let (heard, mixed) = (Arc::<Tape>::default(), Arc::<Tape>::default());
    let dante = streamer(folder.path());
    assert!(!dante.back().unwrap().is_taken);
    let mix = mixes(folder.path(), &heard, &mixed);

    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let mut ticks = Ticks::delayed(grid, Duration::from_millis(TIMING.picture_ms.into()));
    let mut slot = ticks.wait().slot.0;
    let mut mixed_to = now();
    let mut beat = |goes_back: bool| {
        // The mixer's own sound, a tenth of a second ahead.
        let ramp = |place: u64| (place % RAMP) as f32 / RAMP as f32 - 0.5;
        let ahead = now() + u64::from(RATE) / 10;
        let frames: Vec<_> = (mixed_to..ahead).map(|it| [ramp(it), -ramp(it)]).collect();
        mixed.write(mixed_to, &frames);
        mixed_to = ahead;
        // Slots that were missed are made up for, as the engine does it.
        let last = ticks.wait().slot.0;
        for slot in (slot + 1..=last).map(Slot).filter(|_| goes_back) {
            dante.went_out(slot, &dante.sound(slot));
        }
        slot = last;
    };
    let mut seen = Vec::new();
    for _ in 0..30 * 20 {
        beat(true);
        seen.extend(late(&heard));
        if seen.len() == 30 {
            break;
        }
    }
    // As long as it waits here, and 23.04 ms on each of the two ways, of which 10 ms are not on top on the way here.
    let expected = (147.0 + 150.0 + 2.0 * 23.04 - 10.0) * 48.0;
    assert!(
        seen.len() == 30 && seen.iter().all(|late| (late - expected).abs() < 3.0),
        "{seen:?}, not {expected}"
    );
    let back = dante.back().unwrap();
    assert_eq!(
        (back.signal, back.is_taken, back.channels),
        (Signal::Ok, true, ["PGM L", "PGM R"].map(String::from))
    );

    // The engine makes nothing any more.
    (0..45).for_each(|_| beat(false));
    let silent = dante.back().unwrap().silent - back.silent;
    assert!((RATE.into()..2 * u64::from(RATE)).contains(&silent), "{silent}");
    mix.stop();
    let gone = (0..30 * 6).any(|_| {
        beat(true);
        !dante.back().unwrap().is_taken
    });
    assert!(gone, "nobody takes it any more");
}
