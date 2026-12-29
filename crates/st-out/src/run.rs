use std::path::Path;
use std::pin::pin;
use std::time::{Duration, Instant};

use st_beside::{hear, say};
use tokio::net::UnixStream;
use tokio::time::sleep;
use tracing::{info, warn};

use crate::space::Disk;
use crate::writer::Writer;

/// Between two tries to reach the engine.
const TURN: Duration = Duration::from_millis(100);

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
        let (mut from, mut to) = engine.into_split();
        let why = loop {
            let heard = tokio::select! {
                heard = hear(&mut from) => heard,
                () = &mut ends => return writer.close(),
            };
            let answer = match heard {
                Ok(Some(message)) => writer.hear(message, Instant::now()),
                Ok(None) => break "it hung up".into(),
                Err(e) => break e.to_string(),
            };
            if let Some(answer) = answer
                && let Err(e) = say(&mut to, &answer).await
            {
                break e.to_string();
            }
        };
        warn!("the engine is gone: {why}");
        writer.end();
    }
    writer.close();
}

async fn connected(socket: &Path) -> UnixStream {
    let mut is_told = false;
    loop {
        match UnixStream::connect(socket).await {
            Ok(engine) => return engine,
            Err(e) if !std::mem::replace(&mut is_told, true) => warn!("the engine is not there: {e}"),
            Err(_) => {}
        }
        sleep(TURN).await;
    }
}
