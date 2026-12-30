use std::convert::Infallible;
use std::path::Path;
use std::pin::pin;
use std::thread;
use std::time::{Duration, Instant};

use st_beside::reel::Answer;
use st_beside::{connected, hear, say};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::time::timeout;
use tracing::{error, info, warn};

use crate::space::Disk;
use crate::writer::Writer;

/// So often the engine hears how it stands with the disk: people look at it while the file grows.
const ROOM: Duration = Duration::from_secs(2);

/// Writes what the engine at this socket records, until `ends`. When the engine is gone, its file ends and the next one
/// begins with the next engine.
pub async fn run<D: Disk>(socket: &Path, mut writer: Writer<D>, ends: impl Future<Output = ()>) {
    let mut ends = pin!(ends);
    // One that is complete when no engine is there is told to the next one.
    let mut finished = writer.finished();
    loop {
        let engine = tokio::select! {
            engine = connected(socket) => engine,
            () = &mut ends => return writer.close(),
        };
        info!("the engine is there");
        let (from, mut to) = engine.into_split();
        let (note, notes) = unbounded_channel();
        let (room, changed) = (writer.room(), writer.room_changed());
        let why = tokio::select! {
            why = listen(from, &mut writer, &note) => why,
            why = tell(&mut to, notes, &mut finished) => why,
            never = look(room, changed, &note) => match never {},
            () = &mut ends => return close(writer, to, finished).await,
        };
        warn!("the engine is gone: {why}");
        writer.end();
    }
}

/// Ends the last file, and the engine still hears where it is.
async fn close(writer: Writer<impl Disk>, mut to: OwnedWriteHalf, mut finished: UnboundedReceiver<Answer>) {
    // This waits for the disk.
    if let Err(e) = thread::Builder::new().name("close".into()).spawn(move || writer.close()) {
        error!("nobody ends the files: {e}");
    }
    // Nothing comes any more when all of it is on the disk.
    while let Some(answer) = finished.recv().await {
        if let Err(e) = say(&mut to, &answer).await {
            warn!("the engine does not hear of the last file: {e}");
        }
    }
}

/// Until the engine is gone. Gives why.
async fn listen(
    mut from: OwnedReadHalf,
    writer: &mut Writer<impl Disk>,
    note: &UnboundedSender<Answer>,
) -> String {
    loop {
        match hear(&mut from).await {
            Ok(Some(message)) => {
                if let Some(answer) = writer.hear(message, Instant::now()) {
                    let _ = note.send(answer);
                }
            }
            Ok(None) => return "it hung up".into(),
            Err(e) => return e.to_string(),
        }
    }
}

/// The same.
async fn tell(
    to: &mut OwnedWriteHalf,
    mut notes: UnboundedReceiver<Answer>,
    finished: &mut UnboundedReceiver<Answer>,
) -> String {
    loop {
        let answer = tokio::select! {
            Some(answer) = notes.recv() => answer,
            Some(answer) = finished.recv() => answer,
            else => return "nobody has anything to say".into(),
        };
        if let Err(e) = say(to, &answer).await {
            return e.to_string();
        }
    }
}

/// Asks again and again how it stands with the disk, and at once after `changed`. Nobody waits for it but this.
async fn look(
    room: impl Fn() -> Answer + Send + Clone + 'static,
    changed: impl AsyncFn(),
    note: &UnboundedSender<Answer>,
) -> Infallible {
    loop {
        let (ask, (tell, told)) = (room.clone(), oneshot::channel());
        // Not on one of tokio's: a disk that stands would hold it, and the program could not end.
        let asks = thread::Builder::new().name("room".into()).spawn(move || tell.send(ask()));
        if let Err(e) = asks {
            warn!("the disk was not asked for its room: {e}");
        }
        if let Ok(room) = told.await {
            let _ = note.send(room);
        }
        let _ = timeout(ROOM, changed()).await;
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, mpsc};

    use tokio::runtime::Builder;
    use tokio::time::{Instant, sleep, timeout};

    use st_beside::reel::Room;

    use super::*;

    fn room(left: u64) -> Room {
        Room { left, free: Some(left), file: None }
    }

    #[tokio::test(start_paused = true)]
    async fn the_room_is_said_again_and_again() {
        let left = Arc::new(AtomicU64::new(0));
        let asks = move || Answer::Room(room(left.fetch_add(1, Ordering::Relaxed)));
        let (note, mut notes) = unbounded_channel();
        let began = Instant::now();
        tokio::spawn(async move { look(asks, pending::<()>, &note).await });
        for n in 0..3 {
            assert_eq!(notes.recv().await, Some(Answer::Room(room(n))));
            assert_eq!(began.elapsed().as_secs(), 2 * n);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_room_is_said_at_once_when_it_is_another_one() {
        let (note, mut notes) = unbounded_channel();
        let changes = async || sleep(Duration::from_millis(300)).await;
        let began = Instant::now();
        tokio::spawn(async move { look(|| Answer::Room(room(1)), changes, &note).await });
        for n in 0..3 {
            notes.recv().await.unwrap();
            assert_eq!(began.elapsed().as_millis(), 300 * n);
        }
    }

    #[test]
    fn a_disk_that_stands_does_not_hold_the_program() {
        let (goes_on, stands) = mpsc::channel::<()>();
        let stands = Arc::new(Mutex::new(stands));
        let asks = move || {
            let _ = stands.lock().unwrap().recv();
            Answer::Room(room(1))
        };
        let (note, mut notes) = unbounded_channel();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let looks = runtime
            .block_on(async { timeout(Duration::from_millis(50), look(asks, pending::<()>, &note)).await });
        assert!(looks.is_err() && notes.try_recv().is_err());
        drop(runtime);
        drop(goes_on);
    }
}
