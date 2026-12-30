//! The way of what goes out to whoever wants it while the broadcast goes on. Nothing of the broadcast hangs on it.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::timeout;
use tracing::info;

use crate::wire::accept;
use crate::{Said, say};

/// Whoever takes nothing for so long hangs.
const TAKES: Duration = Duration::from_secs(2);

/// Where the engine puts it, slot after slot. It has a receiver for each who takes it, and putting never waits.
pub type Live<T> = broadcast::Sender<Arc<T>>;

/// Gives it to everybody who connects, for as long as the connection lasts. `what` it is stands in the log.
pub async fn serve<T: Said + Send + Sync + 'static>(
    socket: UnixListener,
    what: &'static str,
    live: Live<T>,
) -> Infallible {
    let who = format!("somebody who takes the {what}");
    loop {
        let to = accept(&socket, &who).await;
        tokio::spawn(give(to, what, live.subscribe()));
    }
}

async fn give<T: Said>(mut to: UnixStream, what: &str, mut live: broadcast::Receiver<Arc<T>>) {
    let why = loop {
        let next = match live.recv().await {
            Ok(next) => next,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        match timeout(TAKES, say(&mut to, &*next)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => break e.to_string(),
            Err(_) => break "it takes nothing any more".into(),
        }
    };
    info!("somebody does not take the {what} any more: {why}");
}
