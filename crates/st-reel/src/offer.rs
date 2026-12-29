use std::io::{Error, Result};
use std::time::Duration;

use st_send::Queue;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use tracing::{info, warn};

use crate::message::{Answer, Message, hear, say};

/// `streamer-out` is there much sooner, also after a new start.
const PATIENCE: Duration = Duration::from_secs(5);

/// It has a thread of its own for the disk, so it takes what comes. After this it hangs.
const TAKES: Duration = Duration::from_secs(10);

/// Gives what comes out of the queue to `streamer-out` for as long as a recording is wanted.
///
/// `wanted` has the number of the recording, or none. `tell` hears the number and the file that is written, or none
/// while it is not written. `config` is what the encoder of the sound says of itself. It returns when nobody can want
/// anything any more.
pub async fn offer(
    socket: UnixListener,
    config: &[u8],
    queue: &Queue,
    mut wanted: watch::Receiver<Option<u64>>,
    mut tell: impl FnMut(u64, Option<String>),
) {
    loop {
        let connection = tokio::select! {
            connection = accept(&socket) => connection,
            () = missed(wanted.clone(), &mut tell) => return,
        };
        info!("streamer-out is there");
        let (from, to) = connection.into_split();
        let ended = tokio::select! {
            ended = give(to, config, queue, &mut wanted) => ended,
            ended = listen(from, &mut tell) => ended,
        };
        queue.close();
        match ended {
            Ok(()) => return,
            Err(e) => warn!("streamer-out is gone: {e}"),
        }
    }
}

async fn accept(socket: &UnixListener) -> UnixStream {
    loop {
        match socket.accept().await {
            Ok((connection, _)) => return connection,
            Err(e) => {
                warn!("streamer-out cannot be let in: {e}");
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// While nobody is there, it says so of each recording that is wanted. It returns when nobody can want one any more.
async fn missed(mut wanted: watch::Receiver<Option<u64>>, tell: &mut impl FnMut(u64, Option<String>)) {
    loop {
        let run = *wanted.borrow_and_update();
        let said = async {
            if let Some(run) = run {
                sleep(PATIENCE).await;
                warn!("recording {run}: streamer-out is not there");
                tell(run, None);
            }
            std::future::pending::<()>().await;
        };
        tokio::select! {
            () = said => {}
            changed = wanted.changed() => if changed.is_err() { return },
        }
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
        queue.open();
        let is_wanted = loop {
            // What is said is always said whole: only the wait for the next packet is broken off.
            let packet = tokio::select! {
                biased;
                other = wanted.wait_for(|now| *now != Some(run)) => break other.is_ok(),
                packet = queue.take() => packet,
            };
            put(&mut to, &Message::Packet(packet)).await?;
        };
        queue.close();
        info!("recording {run} ends");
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
async fn listen(mut from: OwnedReadHalf, tell: &mut impl FnMut(u64, Option<String>)) -> Result<()> {
    while let Some(Answer { run, file }) = hear(&mut from).await? {
        tell(run, file);
    }
    Err(Error::other("it hung up"))
}
