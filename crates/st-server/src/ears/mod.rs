//! What goes out and what is in the preview, to hear and as a level, for the pages. The engine gives it only while
//! somebody wants it.

mod meter;
mod page;

use std::io::{Error, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::Utf8Bytes;
use st_api::Levels;
use st_beside::hear;
use st_beside::sound::{Heard, Sounds};
use tokio::net::UnixStream;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, broadcast, watch};
use tokio::time::{sleep, timeout};
use tracing::{info, warn};
use wstack_listen::FRAME;
use wstack_listen::encode::Encoder;

use meter::Meter;

/// The engine gives something thirty times a second. After this it is not there.
const SILENT: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(1);
/// So many messages wait for a page, more than any that keeps up needs.
const WAIT: usize = 16;

/// Listens to the engine for all pages together. A copy is the same one.
#[derive(Clone)]
pub struct Ears(Arc<Inner>);

struct Inner {
    levels: broadcast::Sender<Utf8Bytes>,
    /// What goes out, as packets of Opus.
    program: broadcast::Sender<Bytes>,
    preview: broadcast::Sender<Bytes>,
    /// Somebody wants something new.
    came: Notify,
    /// Whether the engine gives anything.
    is_there: watch::Sender<bool>,
}

/// Where the sound comes from.
enum Source {
    /// The engine listens at this socket. It need not be there yet.
    Engine(PathBuf),
    /// Somebody in this program.
    Here(Sounds),
}

impl Ears {
    /// Of an engine that listens at `socket`. Has to be called inside of tokio.
    pub fn to(socket: PathBuf) -> Self {
        Self::of(Source::Engine(socket))
    }

    /// Of an engine in the same program. Has to be called inside of tokio.
    pub fn here(sounds: Sounds) -> Self {
        Self::of(Source::Here(sounds))
    }

    fn of(source: Source) -> Self {
        let inner = Arc::new(Inner {
            levels: broadcast::channel(WAIT).0,
            program: broadcast::channel(WAIT).0,
            preview: broadcast::channel(WAIT).0,
            came: Notify::new(),
            is_there: watch::channel(false).0,
        });
        tokio::spawn(work(source, Arc::clone(&inner)));
        Self(inner)
    }

    pub(crate) fn routes(self) -> Router {
        page::routes(self)
    }

    /// Everything from now on.
    fn follow<T: Clone>(&self, what: fn(&Inner) -> &broadcast::Sender<T>) -> broadcast::Receiver<T> {
        let follows = what(&self.0).subscribe();
        self.0.came.notify_one();
        follows
    }
}

impl Inner {
    fn is_wanted(&self) -> bool {
        self.levels.receiver_count() + self.program.receiver_count() + self.preview.receiver_count() > 0
    }
}

async fn work(source: Source, inner: Arc<Inner>) {
    loop {
        inner.came.notified().await;
        let mut is_told = false;
        while inner.is_wanted() {
            let ended = listen(&source, &inner, &mut is_told).await;
            inner.is_there.send_if_modified(std::mem::take);
            if let Err(e) = ended {
                if !std::mem::replace(&mut is_told, true) {
                    warn!("there is no sound for the pages: {e}");
                }
                sleep(AGAIN).await;
            }
        }
    }
}

/// While somebody wants anything.
async fn listen(source: &Source, inner: &Inner, is_told: &mut bool) -> Result<()> {
    let mut engine = match source {
        Source::Engine(socket) => Engine::There(UnixStream::connect(socket).await?),
        Source::Here(sounds) => Engine::Here(sounds.subscribe()),
    };
    let (mut program, mut preview) = (Meter::default(), Meter::default());
    let mut voices = [(); 2].map(|()| Voice::default());
    while inner.is_wanted() {
        let next = timeout(SILENT, engine.next()).await;
        let heard = next.unwrap_or_else(|_| Err(Error::other("the engine says nothing")))?;
        if !inner.is_there.send_replace(true) {
            info!("there is sound for the pages");
            *is_told = false;
        }
        let levels = Levels {
            program: Some(program.hear(&heard.program)),
            preview: Some(preview.hear(&heard.preview)),
        };
        // Nobody may be there any more, for each of the three.
        let _ = inner.levels.send(serde_json::to_string(&levels)?.into());
        let sounds = [(&inner.program, &heard.program), (&inner.preview, &heard.preview)];
        for (voice, (listeners, frames)) in voices.iter_mut().zip(sounds) {
            if listeners.receiver_count() == 0 {
                *voice = Voice::default();
                continue;
            }
            for packet in voice.packets(frames)? {
                let _ = listeners.send(packet);
            }
        }
    }
    Ok(())
}

enum Engine {
    There(UnixStream),
    Here(broadcast::Receiver<Arc<Heard>>),
}

impl Engine {
    async fn next(&mut self) -> Result<Arc<Heard>> {
        let gone = || Error::other("the engine hung up");
        match self {
            Self::There(socket) => hear(socket).await?.map(Arc::new).ok_or_else(gone),
            Self::Here(sounds) => loop {
                match sounds.recv().await {
                    Ok(heard) => break Ok(heard),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break Err(gone()),
                }
            },
        }
    }
}

/// Makes packets out of one of the sounds, while somebody listens.
#[derive(Default)]
struct Voice {
    encoder: Option<Encoder>,
    /// Left and right in turn, less than a packet.
    rest: Vec<f32>,
}

impl Voice {
    fn packets(&mut self, frames: &[[f32; 2]]) -> Result<Vec<Bytes>> {
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            none => none.insert(Encoder::new().map_err(Error::other)?),
        };
        self.rest.extend(frames.as_flattened());
        let whole = self.rest.len() / (2 * FRAME) * 2 * FRAME;
        let packets =
            self.rest[..whole].chunks(2 * FRAME).map(|frame| encoder.encode(frame).map(Bytes::from));
        let packets = packets.collect::<std::result::Result<_, _>>().map_err(Error::other)?;
        self.rest.drain(..whole);
        Ok(packets)
    }
}
