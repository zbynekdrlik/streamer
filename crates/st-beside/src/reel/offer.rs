use std::io::{Error, Result};
use std::time::Duration;

use st_send::Queue;
use tokio::net::UnixListener;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use tracing::{info, warn};

use super::Message;
use super::judge::{News, judge};
use crate::wire::accept;
use crate::{hear, say};

/// It has a thread of its own for the disk, so it takes what comes. After this it hangs.
const TAKES: Duration = Duration::from_secs(10);

/// Until the next one is let in after one that ended by itself. Each begins with a key picture, and one that ends again and
/// again would spoil the broadcast with them.
const PAUSE: Duration = Duration::from_secs(1);

/// Gives what comes out of the queue to `streamer-out` for as long as a recording is wanted.
///
/// `wanted` has the number of the recording, or none. `tell` hears the number and the file that is written, or none
/// while it is not written. `config` is what the encoder of the sound says of itself. It returns when nobody can want
/// anything any more.
pub async fn offer(
    socket: UnixListener,
    config: &[u8],
    queue: &Queue,
    wanted: watch::Receiver<Option<u64>>,
    tell: impl FnMut(u64, Option<String>),
) {
    let (note, news) = mpsc::channel(8);
    tokio::select! {
        () = serve(socket, config, queue, wanted.clone(), note) => {}
        never = judge(wanted, news, tell) => match never {},
    }
}

/// One `streamer-out` after the other.
async fn serve(
    socket: UnixListener,
    config: &[u8],
    queue: &Queue,
    mut wanted: watch::Receiver<Option<u64>>,
    note: mpsc::Sender<News>,
) {
    let mut end = wanted.clone();
    loop {
        let connection = tokio::select! {
            connection = accept(&socket, "streamer-out") => connection,
            _ = end.wait_for(|_| false) => return,
        };
        let (from, to) = connection.into_split();
        let ended = tokio::select! {
            ended = give(to, config, queue, &mut wanted) => ended,
            ended = listen(from, &note) => ended,
        };
        queue.close();
        match ended {
            Ok(()) => return,
            Err(e) => warn!("streamer-out is gone: {e}"),
        }
        // Whoever hears it is there as long as this is.
        let _ = note.send(News::Gone).await;
        sleep(PAUSE).await;
    }
}

/// It is well when nobody can want anything any more.
async fn give(
    mut to: OwnedWriteHalf,
    config: &[u8],
    queue: &Queue,
    wanted: &mut watch::Receiver<Option<u64>>,
) -> Result<()> {
    loop {
        let Ok(run) = wanted.wait_for(Option::is_some).await.map(|run| *run) else { return Ok(()) };
        let Some(run) = run else { continue };
        info!("recording {run} begins");
        put(&mut to, &Message::Begin { run, config: config.into() }).await?;
        let (before, mut is_whole) = (queue.left_out(), true);
        queue.open();
        let is_wanted = loop {
            // What is said is always said whole: only the wait for the next packet is broken off.
            let packet = tokio::select! {
                biased;
                other = wanted.wait_for(|now| *now != Some(run)) => break other.is_ok(),
                packet = queue.take() => packet,
            };
            put(&mut to, &Message::Packet(packet)).await?;
            if is_whole && queue.left_out() > before {
                is_whole = false;
                warn!("recording {run}: streamer-out is too slow, pictures are missing in it");
            }
        };
        for packet in queue.close() {
            put(&mut to, &Message::Packet(packet)).await?;
        }
        info!("recording {run} ends, {} pictures are missing in it", queue.left_out() - before);
        put(&mut to, &Message::End).await?;
        if !is_wanted {
            return Ok(());
        }
    }
}

async fn put(to: &mut OwnedWriteHalf, message: &Message) -> Result<()> {
    timeout(TAKES, say(to, message)).await.unwrap_or_else(|_| Err(Error::other("it takes nothing any more")))
}

/// Until it hangs up.
async fn listen(mut from: OwnedReadHalf, note: &mpsc::Sender<News>) -> Result<()> {
    while let Some(answer) = hear(&mut from).await? {
        let _ = note.send(News::Said(answer)).await;
    }
    Err(Error::other("it hung up"))
}
