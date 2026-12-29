use std::convert::Infallible;
use std::path::Path;
use std::pin::pin;
use std::time::{Duration, Instant};

use st_beside::reel::Answer;
use st_beside::{connected, hear, say};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::spawn_blocking;
use tokio::time::sleep;
use tracing::{info, warn};

use crate::space::Disk;
use crate::writer::Writer;

/// So often the engine hears how much can still be recorded.
const ROOM: Duration = Duration::from_secs(10);

/// Writes what the engine at this socket records, until `ends`. When the engine is gone, its file ends and the next one
/// begins with the next engine.
pub async fn run<D: Disk>(socket: &Path, mut writer: Writer<D>, ends: impl Future<Output = ()>) {
    let mut ends = pin!(ends);
    loop {
        let engine = tokio::select! {
            engine = connected(socket) => engine,
            () = &mut ends => break,
        };
        info!("the engine is there");
        let (from, to) = engine.into_split();
        let (note, notes) = unbounded_channel();
        let room = writer.room();
        let why = tokio::select! {
            why = listen(from, &mut writer, &note) => why,
            why = tell(to, notes) => why,
            never = look(room, &note) => match never {},
            () = &mut ends => break,
        };
        warn!("the engine is gone: {why}");
        writer.end();
    }
    writer.close();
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
async fn tell(mut to: OwnedWriteHalf, mut notes: UnboundedReceiver<Answer>) -> String {
    while let Some(answer) = notes.recv().await {
        if let Err(e) = say(&mut to, &answer).await {
            return e.to_string();
        }
    }
    "nobody has anything to say".into()
}

/// Asks again and again how much room is left. Nobody waits for the disk but this.
async fn look(
    room: impl Fn() -> Answer + Send + Clone + 'static,
    note: &UnboundedSender<Answer>,
) -> Infallible {
    loop {
        if let Ok(room) = spawn_blocking(room.clone()).await {
            let _ = note.send(room);
        }
        sleep(ROOM).await;
    }
}
