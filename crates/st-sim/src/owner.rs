use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use st_api::{Computer, Settings, StreamerApi};
use st_beside::back::{Backs, backs};
use st_beside::pages::Wants;
use st_beside::sound::{Sounds, begins_ns, sounds};
use st_core::{News, Setup};
use st_desk::{Clock, Desk};
use tokio::sync::{mpsc, watch};
use tokio::time::{MissedTickBehavior, interval};
use wstack_state::{Link, Request};

use crate::{Pretended, World, tones};

/// How often the time moves on: as often as the real one makes a picture, 30 times a second.
const PICTURE: Duration = Duration::from_micros(33_333);

/// Where the broadcasts are said to go.
const RESTREAMER: &str = "127.0.0.1:1234";

/// A streamer without pictures that runs.
#[derive(Clone)]
pub struct Simulator {
    /// For the server.
    pub link: Link<StreamerApi>,
    /// For what a test makes happen.
    pub pretend: mpsc::Sender<Pretended>,
    /// What there is to hear, a tone for each source.
    pub sounds: Sounds,
    /// The output as it comes back.
    pub backs: Backs,
    /// How the computer is.
    pub computer: watch::Receiver<Computer>,
    /// Which pages would be drawn.
    pub pages: watch::Receiver<Wants>,
}

fn wants(desk: &Desk) -> Wants {
    let Settings { pre, post, .. } = desk.settings();
    Wants { addresses: [pre.clone(), post.clone()], reloads: desk.reloads() }
}

/// Starts it. What is wanted and the settings are kept in `folder`, or nowhere without one. Has to be called inside of tokio.
pub fn start(setup: Setup, folder: Option<PathBuf>) -> io::Result<Simulator> {
    let clock = Clock::start();
    let world = World::new(&setup.box_name, TimeZone::system(), clock.now());
    let mut desk = Desk::open(setup, folder, clock.now())?;
    desk.hear(News::GoesTo(RESTREAMER.into()), clock.now());
    let (link, requests) = Link::new();
    let (pretend, pretended) = mpsc::channel(8);
    let (sounds, backs) = (sounds(), backs());
    let (tell, computer) = watch::channel(world.computer().clone());
    let (draw, pages) = watch::channel(wants(&desk));
    let shown = Shown { sounds: sounds.clone(), backs: backs.clone(), computer: tell, pages: draw };
    tokio::spawn(own(desk, world, clock, requests, pretended, shown));
    Ok(Simulator { link, pretend, sounds, backs, computer, pages })
}

/// What there is beside the state, see [`Simulator`].
struct Shown {
    sounds: Sounds,
    backs: Backs,
    computer: watch::Sender<Computer>,
    pages: watch::Sender<Wants>,
}

async fn own(
    mut desk: Desk,
    mut world: World,
    clock: Clock,
    mut requests: mpsc::Receiver<Request<StreamerApi>>,
    mut pretended: mpsc::Receiver<Pretended>,
    shown: Shown,
) {
    let mut pictures = interval(PICTURE);
    pictures.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut slot = 0;
    loop {
        tokio::select! {
            _ = pictures.tick() => {
                slot = next(slot, clock.now().wall_ms);
                if shown.sounds.receiver_count() > 0 {
                    let _ = shown.sounds.send(Arc::new(tones::heard(desk.state(), slot)));
                }
                if shown.backs.receiver_count() > 0 {
                    let back = world.back(begins_ns(slot), || tones::heard(desk.state(), slot).program);
                    let _ = shown.backs.send(Arc::new(back));
                }
            }
            request = requests.recv() => match request {
                Some(request) => {
                    desk.serve(request, clock.now(), &world);
                    shown.pages.send_replace(wants(&desk));
                }
                None => return,
            },
            Some(what) = pretended.recv() => {
                world.pretend(what, clock.now());
                shown.computer.send_replace(world.computer().clone());
            }
        }
        let now = clock.now();
        desk.step(now);
        world.pages(wants(&desk).addresses.map(|address| !address.is_empty()));
        for news in world.follow(&desk.wanted(), now) {
            desk.hear(news, now);
        }
    }
}

/// The slots go on one by one, so that a tone has no hole, and stay near those of the clock, as on a stream computer.
fn next(slot: i64, now_ms: u64) -> i64 {
    let now = now_ms as i64 * 30 / 1000;
    if (now - slot).abs() > 3 { now } else { slot + 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_follows_the_other_unless_the_clock_is_elsewhere() {
        assert_eq!(next(0, 1_798_700_000_000), 53_961_000_000);
        assert_eq!([397, 398, 403, 404].map(|slot| next(slot, 13_334)), [398, 399, 404, 400]);
    }
}
