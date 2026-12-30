//! How it goes with the broadcast in the network, from the program that sends it there.

use std::path::{Path, PathBuf};
use std::time::Duration;

use st_api::{NdiOutput, Signal};
use st_beside::hear;
use st_beside::ndi::Goes;
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use tracing::{info, warn};

/// It says something every second. After this it is not there.
const SILENT: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(1);

/// The newest of what `streamer-ndi` says. A copy is the same one.
#[derive(Clone)]
pub struct Ndi(watch::Receiver<Option<NdiOutput>>);

impl Ndi {
    /// Of a program that says it at `socket`. It need not be there yet. Has to be called inside of tokio.
    pub fn to(socket: PathBuf) -> Self {
        let (tell, now) = watch::channel(None);
        tokio::spawn(async move { follow(&socket, &tell).await });
        Self(now)
    }

    /// None while it says nothing.
    pub(crate) fn now(&self) -> Option<NdiOutput> {
        self.0.borrow().clone()
    }
}

/// As long as anybody can ask.
async fn follow(socket: &Path, tell: &watch::Sender<Option<NdiOutput>>) {
    while !tell.is_closed() {
        if let Ok(mut from) = UnixStream::connect(socket).await {
            info!("streamer-ndi is there");
            while let Ok(Ok(Some(goes))) = timeout(SILENT, hear(&mut from)).await {
                tell.send_replace(Some(output(goes)));
            }
            warn!("streamer-ndi says nothing any more");
            tell.send_replace(None);
        }
        sleep(AGAIN).await;
    }
}

fn output(Goes { name, receivers, trouble }: Goes) -> NdiOutput {
    let signal = if trouble.is_none() { Signal::Ok } else { Signal::Lost };
    NdiOutput { name, signal, receivers, error: trouble }
}
