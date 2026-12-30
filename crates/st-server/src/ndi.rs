//! How it goes with the broadcast in the network, from the program that sends it there.

use std::path::{Path, PathBuf};
use std::time::Duration;

use st_api::{NdiOutput, Signal};
use st_beside::hear;
use st_beside::ndi::Goes;
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tracing::{info, warn};

/// It says something every second. After this it is not there.
const SILENT: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(1);
/// It begins anew in a second or two.
const GONE: Duration = Duration::from_secs(5);

/// The newest of what `streamer-ndi` says. A copy is the same one.
#[derive(Clone)]
pub struct Ndi(watch::Receiver<Heard>);

/// None since then.
type Heard = Result<NdiOutput, Instant>;

impl Ndi {
    /// Of a program that says it at `socket`. It need not be there yet. Has to be called inside of tokio.
    pub fn to(socket: PathBuf) -> Self {
        let (tell, now) = watch::channel(Err(Instant::now()));
        tokio::spawn(async move { follow(&socket, &tell).await });
        Self(now)
    }

    /// None while it says nothing.
    pub(crate) fn now(&self) -> Option<NdiOutput> {
        self.0.borrow().clone().ok()
    }

    /// Whether it has said nothing for longer than a start of it takes.
    pub(crate) fn is_gone(&self) -> bool {
        self.0.borrow().as_ref().is_err_and(|since| since.elapsed() >= GONE)
    }
}

/// As long as anybody can ask.
async fn follow(socket: &Path, tell: &watch::Sender<Heard>) {
    while !tell.is_closed() {
        if let Ok(mut from) = UnixStream::connect(socket).await {
            // One that is stuck takes a connection and says nothing, and then it is silent for as long as before.
            let mut is_heard = false;
            while let Ok(Ok(Some(goes))) = timeout(SILENT, hear(&mut from)).await {
                if !std::mem::replace(&mut is_heard, true) {
                    info!("streamer-ndi is there");
                }
                tell.send_modify(|it| *it = Ok(output(goes)));
            }
            if is_heard {
                warn!("streamer-ndi says nothing any more");
                tell.send_modify(|it| *it = Err(Instant::now()));
            }
        }
        sleep(AGAIN).await;
    }
}

fn output(Goes { name, receivers, trouble }: Goes) -> NdiOutput {
    let signal = if trouble.is_none() { Signal::Ok } else { Signal::Lost };
    NdiOutput { name, signal, receivers, error: trouble }
}
