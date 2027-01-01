use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Duration;

use st_beside::written::{Run, Written};
use st_beside::{connected, hear};
use st_send::{Packet, Reader, Restreamer, Trouble};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tracing::{info, warn};

/// Between two tries to get the broadcast back.
const AGAIN: Duration = Duration::from_millis(100);

/// It takes a moment until restreamer has something of a broadcast. After this it is no beginning any more.
const BEGINS: Duration = Duration::from_secs(3);

/// Something comes more than seventy times a second. After this a new connection is worth a try.
const SILENT: Duration = Duration::from_secs(5);

/// What came.
#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// The engine is there, and not the one from before.
    Engine,
    Written(Written),
    /// Restreamer begins to give the broadcast with this number back. Everything of an earlier connection is over.
    Begins(u64),
    Came(u64, Packet),
}

/// Takes what the engine writes, whenever it is there, and says which broadcast it wants. It ends when nobody hears it.
pub async fn of_engine(engine: &Path, asks: &watch::Sender<Option<Run>>, tell: &Sender<News>) {
    loop {
        let mut from = connected(engine).await;
        info!("the engine is there");
        if tell.send(News::Engine).is_err() {
            return;
        }
        let why = loop {
            match hear::<Written>(&mut from).await {
                Ok(Some(written)) => {
                    asks.send_if_modified(|run| {
                        let is_new = *run != written.run;
                        run.clone_from(&written.run);
                        is_new
                    });
                    if tell.send(News::Written(written)).is_err() {
                        return;
                    }
                }
                Ok(None) => break "it hung up".into(),
                Err(e) => break e.to_string(),
            }
        };
        warn!("the engine is gone: {why}");
    }
}

/// Takes each broadcast that is asked for back from restreamer, for as long as it is wanted. It ends when nobody asks
/// any more, or hears it.
pub async fn of_restreamer(mut asks: watch::Receiver<Option<Run>>, tell: &Sender<News>) {
    loop {
        let run = asks.borrow_and_update().clone();
        let back = async {
            match &run {
                Some(run) => give_back(run, tell).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            asked = asks.changed() => if asked.is_err() { return },
            () = back => return,
        }
    }
}

/// Until nobody hears it.
async fn give_back(run: &Run, tell: &Sender<News>) {
    let restreamer: Restreamer = match run.to.parse() {
        Ok(restreamer) => restreamer,
        Err(e) => {
            warn!("the broadcast goes where nobody can take it back: {e}");
            return std::future::pending().await;
        }
    };
    // Since when nothing comes, and whether that is in the log.
    let (mut since, mut is_told) = (Instant::now(), false);
    loop {
        let mut comes = false;
        let why = match connection(&restreamer, run.number, &mut comes, tell).await {
            Ok(()) => return,
            Err(e) => e,
        };
        if comes {
            info!("the broadcast does not come back any more: {why}");
            (since, is_told) = (Instant::now(), false);
        } else if since.elapsed() >= BEGINS && !std::mem::replace(&mut is_told, true) {
            warn!("the broadcast does not come back from {}: {why}", restreamer.address());
        }
        sleep(AGAIN).await;
    }
}

/// Until nobody hears it, or something is wrong with the connection. `comes` says that something came over it.
async fn connection(
    restreamer: &Restreamer,
    run: u64,
    comes: &mut bool,
    tell: &Sender<News>,
) -> Result<(), Trouble> {
    let mut playing = timeout(SILENT, restreamer.play()).await.map_err(|_| "it does not answer")??;
    let mut reader = Reader::default();
    loop {
        let tag = timeout(SILENT, playing.next()).await.map_err(|_| "nothing comes")??;
        if !std::mem::replace(comes, true) {
            info!("the broadcast comes back from {}", restreamer.address());
            if tell.send(News::Begins(run)).is_err() {
                return Ok(());
            }
        }
        if let Some(packet) = reader.read(&tag)
            && tell.send(News::Came(run, packet)).is_err()
        {
            return Ok(());
        }
    }
}
