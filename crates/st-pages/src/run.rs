use std::convert::Infallible;
use std::path::Path;
use std::time::Duration;

use st_beside::pages::Message;
use st_beside::{connected, say};
use tokio::io::AsyncReadExt;
use tokio::net::UnixStream;
use tokio::time::{Instant, MissedTickBehavior, interval};
use tracing::{info, warn};

use crate::News;

/// The engine takes a program that says nothing for five seconds for one that hangs.
const LIVES: Duration = Duration::from_secs(1);

/// Tells the engine at this unix socket everything new, also one that was started again.
pub async fn run(socket: &Path, news: &News) -> Infallible {
    loop {
        let engine = connected(socket).await;
        info!("the engine is there");
        let why = tell(engine, news).await;
        warn!("the engine is gone: {why}");
    }
}

/// Until it is gone. Gives why.
async fn tell(engine: UnixStream, news: &News) -> String {
    let (mut from, mut to) = engine.into_split();
    news.begin();
    let mut lives = interval(LIVES);
    lives.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut said = None;
    loop {
        let message = tokio::select! {
            _ = lives.tick() => None,
            message = news.next() => Some(message),
            // It never says anything, so it hung up.
            _ = from.read_u8() => return "it hung up".into(),
        };
        // Also before the picture that changed it: the engine would take the page for a broken one for up to a second.
        let works = Some(news.work(Instant::now()));
        let is_alive = (message.is_none() || said != works).then_some(works).flatten();
        said = works;
        for message in is_alive.map(|works| Message::Lives { works }).into_iter().chain(message) {
            if let Err(e) = say(&mut to, &message).await {
                return e.to_string();
            }
        }
    }
}
