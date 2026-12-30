use std::convert::Infallible;
use std::path::Path;
use std::time::Duration;

use st_beside::pages::{Message, Wants};
use st_beside::{connected, hear, say};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::{Instant, MissedTickBehavior, interval};
use tracing::{info, warn};

use crate::News;

/// The engine takes a program that says nothing for five seconds for one that hangs.
const LIVES: Duration = Duration::from_secs(1);

/// Tells the engine at this unix socket everything new, also one that was started again. `wants` gets the addresses of
/// PRE and POST from it, and which of them are to be loaded anew.
pub async fn run(socket: &Path, news: &News, mut wants: impl FnMut([String; 2], [bool; 2])) -> Infallible {
    loop {
        let (from, to) = connected(socket).await.into_split();
        info!("the engine is there");
        let why = tokio::select! {
            why = listen(from, &mut wants) => why,
            why = tell(to, news) => why,
        };
        warn!("the engine is gone: {why}");
    }
}

/// Until it is gone. Gives why.
async fn listen(mut from: OwnedReadHalf, wants: &mut impl FnMut([String; 2], [bool; 2])) -> String {
    // One that was started again counts from the beginning, and that is no wish.
    let mut before = None;
    loop {
        let Wants { addresses, reloads } = match hear(&mut from).await {
            Ok(Some(now)) => now,
            Ok(None) => return "it hung up".into(),
            Err(e) => return e.to_string(),
        };
        let before = before.replace(reloads).unwrap_or(reloads);
        wants(addresses, [0, 1].map(|page| before[page] != reloads[page]));
    }
}

/// The same.
async fn tell(mut to: OwnedWriteHalf, news: &News) -> String {
    news.begin();
    let mut lives = interval(LIVES);
    lives.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut said = None;
    loop {
        let message = tokio::select! {
            _ = lives.tick() => None,
            message = news.next() => Some(message),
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
