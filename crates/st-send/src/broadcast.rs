use std::fmt::Display;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tracing::{info, warn};

use crate::{Queue, Tag, Tags};

/// A computer that answers at all does it much sooner.
const CONNECT: Duration = Duration::from_secs(5);

/// restreamer says yes before it looks whether the last connection is really gone, and closes the new one a moment
/// later. So only what still goes through after this time counts.
const PROVEN: Duration = Duration::from_millis(300);

/// Meanwhile the queue gets full, and the pictures after it would be of no use.
const SEND: Duration = Duration::from_secs(2);

/// Before the next try.
const AGAIN: Duration = Duration::from_secs(1);

/// Where the broadcast goes.
pub trait Target: Sync {
    type Connection: Connection;
    type Error: Display + Send;

    fn connect(&self) -> impl Future<Output = Result<Self::Connection, Self::Error>> + Send;
}

/// It ends when it is dropped.
pub trait Connection: Send {
    type Error: Display + Send;

    fn send(&mut self, tag: &Tag) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Sends what comes out of the queue for as long as a broadcast is wanted, and connects again by itself.
///
/// `wanted` has the number of the broadcast, or none. `tell` hears the number and whether it goes out. `config` is what
/// the encoder of the sound says of itself. It returns when nobody can want anything any more.
pub async fn broadcast<T: Target>(
    target: &T,
    config: &[u8],
    queue: &Queue,
    mut wanted: watch::Receiver<Option<u64>>,
    mut tell: impl FnMut(u64, bool),
) {
    loop {
        let Ok(run) = wanted.wait_for(Option::is_some).await.map(|run| *run) else { return };
        let Some(run) = run else { continue };
        info!("broadcast {run} begins");
        loop {
            let ended = tokio::select! {
                other = wanted.wait_for(|now| *now != Some(run)) => Ok(other.is_ok()),
                why = send(target, config, queue, || tell(run, true)) => Err(why),
            };
            queue.close();
            match ended {
                Ok(true) => break,
                Ok(false) => return,
                Err(why) => warn!("broadcast {run}: {why}"),
            }
            tell(run, false);
            sleep(AGAIN).await;
        }
        info!("broadcast {run} ends");
    }
}

/// One connection, until something is wrong with it. Says what that was.
async fn send<T: Target>(target: &T, config: &[u8], queue: &Queue, live: impl FnOnce()) -> String {
    let mut connection = match timeout(CONNECT, target.connect()).await {
        Ok(Ok(connection)) => connection,
        Ok(Err(e)) => return format!("no connection: {e}"),
        Err(_) => return "no connection in time".into(),
    };
    queue.open();
    let mut tags = Tags::new(config);
    let proven = Instant::now() + PROVEN;
    let mut live = Some(live);
    loop {
        let packet = queue.take().await;
        for tag in tags.of(&packet) {
            let is_proven = Instant::now() >= proven;
            match timeout(SEND, connection.send(&tag)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return format!("the connection is gone: {e}"),
                Err(_) => return "nobody takes anything any more".into(),
            }
            if let Some(live) = live.take_if(|_| is_proven) {
                live();
            }
        }
    }
}
