use std::io;
use std::path::PathBuf;
use std::time::Duration;

use jiff::tz::TimeZone;
use st_api::StreamerApi;
use st_core::Setup;
use st_desk::{Clock, Desk};
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};
use wstack_state::{Link, Request};

use crate::{Pretended, World};

/// How often the time moves on: as often as the real one makes a picture, 30 times a second.
const PICTURE: Duration = Duration::from_micros(33_333);

/// A streamer without pictures that runs.
#[derive(Clone)]
pub struct Simulator {
    /// For the server.
    pub link: Link<StreamerApi>,
    /// For what a test makes happen.
    pub pretend: mpsc::Sender<Pretended>,
}

/// Starts it. What is wanted and the settings are kept in `folder`, or nowhere without one. Has to be called inside of tokio.
pub fn start(setup: Setup, folder: Option<PathBuf>) -> io::Result<Simulator> {
    let clock = Clock::start();
    let world = World::new(&setup.box_name, TimeZone::system(), clock.now());
    let desk = Desk::open(setup, folder, clock.now())?;
    let (link, requests) = Link::new();
    let (pretend, pretended) = mpsc::channel(8);
    tokio::spawn(own(desk, world, clock, requests, pretended));
    Ok(Simulator { link, pretend })
}

async fn own(
    mut desk: Desk,
    mut world: World,
    clock: Clock,
    mut requests: mpsc::Receiver<Request<StreamerApi>>,
    mut pretended: mpsc::Receiver<Pretended>,
) {
    let mut pictures = interval(PICTURE);
    pictures.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = pictures.tick() => {}
            request = requests.recv() => match request {
                Some(request) => desk.serve(request, clock.now(), || world.inputs()),
                None => return,
            },
            Some(what) = pretended.recv() => world.pretend(what),
        }
        let now = clock.now();
        desk.step(now);
        for news in world.follow(&desk.wanted(), now) {
            desk.hear(news, now);
        }
    }
}
