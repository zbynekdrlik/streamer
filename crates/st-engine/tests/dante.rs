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
use st_sound::{Frame, PICTURE};

const NETWORK: u32 = 96_000;
const TIMING: Timing = Timing { picture_ms: 893, sound_ms: 147 };
const HERE: Place = Place::Ip(Ipv4Addr::LOCALHOST);
/// How long the ramp is that says to each sample its place.
const RAMP: u64 = RATE as u64;

fn streamer(folder: &Path) -> Dante {
    let hears = ["STREAM L@mix-test", "STREAM R@mix-test"].map(|it| it.parse().unwrap());
    let device = device("streamer-test".into(), folder.join("streamer.toml"), NETWORK, &hears);
    // The clock of this computer, as nobody here gives one for the network.
    Dante::start(device.test_clock_ppm(0.0), HERE, TIMING).unwrap()
}

/// It sends what is on the tape.
fn mixes(folder: &Path, sends: &Arc<Tape>) -> Taped {
    let config = Config::new("mix-test", folder.join("mix.toml"))
        .rx(["L", "R"])
        .tx(["STREAM L", "STREAM R"])
        .network_rate(NETWORK)
        // As streamer's. Another one would be made to fit in whole blocks.
        .network_latency_ns(1_000_000)
        .receive_buffer_ns(22_041_666)
        .ports(Ports { arc: 4441, cmc: 8801, flows: 4456 })
        .process_id(1)
        .test_clock_ppm(0.0);
    Taped::start_both(config, HERE, Arc::default(), Arc::clone(sends)).unwrap()
}

fn now() -> u64 {
    place(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as i64)
}

/// How many places before the picture of the slot goes out this sound left the mixer. None while it is not whole.
fn late(slot: Slot, sound: &[Frame; PICTURE]) -> Option<f64> {
    let goes_out = slot.0 * PICTURE as u64 + u64::from(TIMING.picture_ms) * u64::from(RATE) / 1000;
    let mut lates: Vec<f64> = (goes_out..)
        .zip(sound)
        // The right one goes the other way round. Near its jump the filter bends the ramp.
        .filter(|(_, [left, right])| (0.01..0.45).contains(&left.abs()) && (left + right).abs() < 1e-3)
        .map(|(place, [left, _])| {
            ((place % RAMP) as f64 - (f64::from(*left) + 0.5) * RAMP as f64).rem_euclid(RAMP as f64)
        })
        .collect();
    lates.sort_by(f64::total_cmp);
    let is_whole = lates.len() == PICTURE && lates[PICTURE - 1] - lates[0] < 2.0;
    is_whole.then(|| lates[PICTURE / 2])
}

/// The sound of a service comes from the mixer and goes out with its picture.
#[test]
fn what_the_mixer_sends_goes_out_at_its_time() {
    let folder = tempfile::tempdir().unwrap();
    let mixed = Arc::<Tape>::default();
    let dante = streamer(folder.path());
    assert_eq!(dante.input().signal, Signal::Off);
    let mix = mixes(folder.path(), &mixed);

    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let mut ticks = Ticks::delayed(grid, Duration::from_millis(TIMING.picture_ms.into()));
    let mut mixed_to = now();
    let mut seen = Vec::new();
    for _ in 0..30 * 20 {
        // The mixer's own sound, a tenth of a second ahead.
        let ramp = |place: u64| (place % RAMP) as f32 / RAMP as f32 - 0.5;
        let ahead = now() + u64::from(RATE) / 10;
        let frames: Vec<_> = (mixed_to..ahead).map(|it| [ramp(it), -ramp(it)]).collect();
        mixed.write(mixed_to, &frames);
        mixed_to = ahead;
        let slot = ticks.wait().slot;
        seen.extend(late(slot, &dante.sound(slot)));
        if seen.len() == 30 {
            break;
        }
    }
    // As long as it waits here, and 23.04 ms on the way, of which 10 ms are not on top.
    let expected = (147.0 + 23.04 - 10.0) * 48.0;
    assert!(
        seen.len() == 30 && seen.iter().all(|late| (late - expected).abs() < 3.0),
        "{seen:?}, not {expected}"
    );
    assert_eq!(dante.input().signal, Signal::Ok);
    mix.stop();
}
