use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use st_api::{Computer, StreamerApi};
use st_beside::sound::{Sounds, sounds};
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
    /// How the computer is.
    pub computer: watch::Receiver<Computer>,
}

/// Starts it. What is wanted and the settings are kept in `folder`, or nowhere without one. Has to be called inside of tokio.
pub fn start(setup: Setup, folder: Option<PathBuf>) -> io::Result<Simulator> {
    let clock = Clock::start();
    let world = World::new(&setup.box_name, TimeZone::system(), clock.now());
    let mut desk = Desk::open(setup, folder, clock.now())?;
    desk.hear(News::GoesTo(RESTREAMER.into()), clock.now());
    let (link, requests) = Link::new();
    let (pretend, pretended) = mpsc::channel(8);
    let sounds = sounds();
    let (tell, computer) = watch::channel(world.computer().clone());
    tokio::spawn(own(desk, world, clock, requests, pretended, sounds.clone(), tell));
    Ok(Simulator { link, pretend, sounds, computer })
}

async fn own(
    mut desk: Desk,
    mut world: World,
    clock: Clock,
    mut requests: mpsc::Receiver<Request<StreamerApi>>,
    mut pretended: mpsc::Receiver<Pretended>,
    sounds: Sounds,
    computer: watch::Sender<Computer>,
) {
    let mut pictures = interval(PICTURE);
    pictures.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut slot = 0;
    loop {
        tokio::select! {
            _ = pictures.tick() => {
                slot += 1;
                if sounds.receiver_count() > 0 {
                    let _ = sounds.send(Arc::new(tones::heard(desk.state(), slot)));
                }
            }
            request = requests.recv() => match request {
                Some(request) => desk.serve(request, clock.now(), &world),
                None => return,
            },
            Some(what) = pretended.recv() => {
                world.pretend(what);
                computer.send_replace(world.computer().clone());
            }
        }
        let now = clock.now();
        desk.step(now);
        for news in world.follow(&desk.wanted(), now) {
            desk.hear(news, now);
        }
    }
}
