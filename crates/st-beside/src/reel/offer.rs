use std::future::pending;
use std::io::{Error, ErrorKind, Result};
use std::pin::pin;
use std::time::Duration;

use st_send::Queue;
use tokio::net::UnixListener;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use tracing::{info, warn};

use super::judge::{News, judge};
use super::{Answer, Message, Room};
use crate::wire::accept;
use crate::{hear, say};

/// It has a thread of its own for the disk, so it takes what comes. After this it hangs.
const TAKES: Duration = Duration::from_secs(10);

/// Until the next one is let in after one that ended by itself. Each begins with a key picture, and one that ends again and
/// again would spoil the broadcast with them.
const PAUSE: Duration = Duration::from_secs(1);

/// What the engine hears of `streamer-out`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The file into which the recording with this number is written, or none while it is not written.
    File(u64, Option<String>),
    /// None while nobody is there who knows.
    Room(Option<Room>),
    /// The file at this path is complete.
    Finished(String),
}

/// Gives what comes out of the queue to `streamer-out` for as long as a recording is wanted.
///
/// `wanted` has the number of the recording, or none. `config` is what the encoder of the sound says of itself, and `free`
/// how many bytes of the disk stay free. It returns when nobody can want anything any more.
pub async fn offer(
    socket: UnixListener,
    config: &[u8],
    queue: &Queue,
    wanted: watch::Receiver<Option<u64>>,
    free: watch::Receiver<u64>,
    tell: impl Fn(Told),
) {
    let (note, news) = mpsc::channel(8);
    let file = |run, name| tell(Told::File(run, name));
    tokio::select! {
        () = serve(socket, config, queue, wanted.clone(), free, note, &tell) => {}
        never = judge(wanted, news, file) => match never {},
    }
}

/// One `streamer-out` after the other.
async fn serve(
    socket: UnixListener,
    config: &[u8],
    queue: &Queue,
    mut wanted: watch::Receiver<Option<u64>>,
    free: watch::Receiver<u64>,
    note: mpsc::Sender<News>,
    tell: impl Fn(Told),
) {
    let mut end = wanted.clone();
    loop {
        let connection = tokio::select! {
            connection = accept(&socket, "streamer-out") => connection,
            _ = end.wait_for(|_| false) => return,
        };
        let (from, to) = connection.into_split();
        let mut hears = pin!(listen(from, &note, &tell));
        let ended = tokio::select! {
            ended = give(to, config, queue, &mut wanted, free.clone()) => {
                // What it said before it hung up is still there. One that takes nothing any more did not hang up.
                if ended.as_ref().is_err_and(|e| e.kind() != ErrorKind::Other) {
                    let _ = timeout(PAUSE, &mut hears).await;
                }
                ended
            }
            ended = &mut hears => ended,
        };
        queue.close();
        tell(Told::Room(None));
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
    mut free: watch::Receiver<u64>,
) -> Result<()> {
    free.mark_changed();
    loop {
        let is_other = tokio::select! {
            biased;
            bytes = other(&mut free) => Some(bytes),
            run = wanted.wait_for(Option::is_some) => match run {
                Ok(_) => None,
                Err(_) => return Ok(()),
            },
        };
        if let Some(bytes) = is_other {
            put(&mut to, &Message::Free(bytes)).await?;
            continue;
        }
        let Some(run) = *wanted.borrow() else { continue };
        info!("recording {run} begins");
        put(&mut to, &Message::Begin { run, config: config.into() }).await?;
        let (before, mut is_whole) = (queue.left_out(), true);
        queue.open();
        let is_wanted = loop {
            // What is said is always said whole: only the wait for the next packet is broken off.
            let message = tokio::select! {
                biased;
                other = wanted.wait_for(|now| *now != Some(run)) => break other.is_ok(),
                bytes = other(&mut free) => Message::Free(bytes),
                packet = queue.take() => Message::Packet(packet),
            };
            put(&mut to, &message).await?;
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

/// How many bytes stay free, as soon as that is another number.
async fn other(free: &mut watch::Receiver<u64>) -> u64 {
    if free.changed().await.is_err() {
        // Nobody can say another one any more.
        pending::<()>().await;
    }
    *free.borrow_and_update()
}

async fn put(to: &mut OwnedWriteHalf, message: &Message) -> Result<()> {
    timeout(TAKES, say(to, message)).await.unwrap_or_else(|_| Err(Error::other("it takes nothing any more")))
}

/// Until it hangs up.
async fn listen(mut from: OwnedReadHalf, note: &mpsc::Sender<News>, tell: impl Fn(Told)) -> Result<()> {
    while let Some(answer) = hear(&mut from).await? {
        match answer {
            Answer::File { run, name } => drop(note.send(News::Said(run, name)).await),
            Answer::Room(room) => tell(Told::Room(Some(room))),
            Answer::Finished(path) => tell(Told::Finished(path)),
        }
    }
    Err(Error::other("it hung up"))
}
