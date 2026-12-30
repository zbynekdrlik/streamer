//! What goes out, for the network: the picture and the sound come from the engine, `ndi-output` of vstack sends them.

mod ears;
mod eyes;

use std::path::{Path, PathBuf};
use std::time::Duration;

use ndi_output::{Grid, Pictures, Sound, Source};
use st_beside::{Said, connected, hear};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tracing::warn;

use ears::Ears;
use eyes::Eyes;

/// Before the engine is asked again.
const TURN: Duration = Duration::from_millis(100);

/// What the engine gives at its sockets.
pub struct Broadcast {
    pub grid: Grid,
    /// Where it gives its pictures.
    pub sights: PathBuf,
    /// Where it gives its sound.
    pub sounds: PathBuf,
    /// Hears the engine.
    pub runtime: Handle,
}

/// There is only one thing to show. The engine is asked for it while somebody receives it.
impl Source for Broadcast {
    fn pictures(&self, _: &str) -> anyhow::Result<Box<dyn Pictures>> {
        Ok(Box::new(Eyes::open(self)))
    }

    fn sound(&self, _: &str) -> Option<Box<dyn Sound>> {
        Some(Box::new(Ears::open(self)))
    }
}

/// Takes what the engine gives at this socket, also after it was away.
async fn follow<T: Said>(socket: &Path, what: &str, mut take: impl FnMut(T)) {
    loop {
        let mut engine = connected(socket).await;
        let why = loop {
            match hear(&mut engine).await {
                Ok(Some(next)) => take(next),
                Ok(None) => break "it hung up".into(),
                Err(e) => break e.to_string(),
            }
        };
        warn!("the engine gives no {what} any more: {why}");
        sleep(TURN).await;
    }
}

/// It ends with whoever has it.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}
