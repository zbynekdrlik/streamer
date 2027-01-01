//! What goes out and what is in the preview, to hear and as a level, for the pages. What goes out is the output as it
//! comes back. The preview is given by the engine, only while somebody wants it.

mod meter;
mod output;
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
use tracing::{error, info, warn};
use wstack_listen::encode::Encoder;
use wstack_listen::{FRAME, RATE, timed};

use meter::Meter;
use output::Loudest;
use page::What;

use crate::Returns;

/// The engine gives something thirty times a second. After this it is not there.
const SILENT: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(1);
/// The times of two slots are not quite as far from each other as their samples say. More than this is a hole, in ns.
const HOLE: i64 = 1_000_000;
/// So many messages wait for a page, more than any that keeps up needs.
const WAIT: usize = 16;

/// Listens for all pages together. A copy is the same one.
#[derive(Clone)]
pub struct Ears(Arc<Inner>);

struct Inner {
    /// Of both, as often as the engine gives the preview.
    levels: broadcast::Sender<Utf8Bytes>,
    loudest: Loudest,
    program: Side,
    preview: Side,
    /// Somebody wants something new.
    came: Notify,
}

/// One of the two, for whoever listens to it.
struct Side {
    /// Of Opus.
    packets: broadcast::Sender<Bytes>,
    /// Whether anything of it comes.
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
            loudest: Loudest::default(),
            program: Side::new(),
            preview: Side::new(),
            came: Notify::new(),
        });
        tokio::spawn(work(source, Arc::clone(&inner)));
        Self(inner)
    }

    /// What goes out is heard as it comes back.
    pub(crate) fn routes(self, returns: &Returns) -> Router {
        tokio::spawn(output::play(returns.play(), Arc::clone(&self.0)));
        page::routes(self)
    }

    /// Everything from now on, and whether anything comes.
    fn follow<T: Clone>(&self, what: What<T>) -> (broadcast::Receiver<T>, watch::Receiver<bool>) {
        let (gives, is_there) = what(&self.0);
        let follows = (gives.subscribe(), is_there.subscribe());
        self.0.came.notify_one();
        follows
    }
}

impl Inner {
    /// Whether the engine has to give anything.
    fn is_wanted(&self) -> bool {
        self.levels.receiver_count() + self.preview.packets.receiver_count() > 0
    }
}

impl Side {
    fn new() -> Self {
        Self { packets: broadcast::channel(WAIT).0, is_there: watch::channel(false).0 }
    }

    fn say(&self, voice: &mut Voice, at_ns: i64, frames: &[[f32; 2]]) {
        match voice.packets(at_ns, frames) {
            // Nobody may be there any more.
            Ok(packets) => {
                // The pictures have the times of the same clock, so that the page shows each with its sound.
                packets
                    .into_iter()
                    .for_each(|(at, packet)| drop(self.packets.send(timed(at, &packet).into())));
            }
            Err(e) => error!("a piece of the sound for the pages is missing: {e}"),
        }
    }
}

async fn work(source: Source, inner: Arc<Inner>) {
    loop {
        inner.came.notified().await;
        let mut is_told = false;
        while inner.is_wanted() {
            let ended = listen(&source, &inner, &mut is_told).await;
            inner.preview.is_there.send_if_modified(std::mem::take);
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
    let (mut meter, mut voice) = (Meter::default(), None);
    while inner.is_wanted() {
        let next = timeout(SILENT, engine.next()).await;
        let heard = next.unwrap_or_else(|_| Err(Error::other("the engine says nothing")))?;
        if !inner.preview.is_there.send_replace(true) {
            info!("there is sound for the pages");
            *is_told = false;
        }
        let levels = Levels { program: inner.loudest.look(), preview: Some(meter.hear(&heard.preview)) };
        // Nobody may be there any more.
        let _ = inner.levels.send(serde_json::to_string(&levels)?.into());
        if inner.preview.packets.receiver_count() != 0 {
            inner.preview.say(voice.get_or_insert_default(), heard.at_ns(), &heard.preview);
        } else {
            voice = None;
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
    /// When it goes on, in ns since 1970.
    next: i64,
}

/// How long so many samples last, in ns.
fn lasts(frames: usize) -> i64 {
    frames as i64 * 1_000_000_000 / i64::from(RATE)
}

impl Voice {
    /// `at` is when `frames` begin, in ns since 1970. Each packet comes with the same of its own.
    fn packets(&mut self, at: i64, frames: &[[f32; 2]]) -> Result<Vec<(i64, Vec<u8>)>> {
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            none => none.insert(Encoder::new().map_err(Error::other)?),
        };
        // What waits from before a hole would be heard at a wrong time.
        if (at - self.next).abs() > HOLE {
            self.rest.clear();
        }
        self.next = at + lasts(frames.len());
        let begins = at - lasts(self.rest.len() / 2);
        self.rest.extend(frames.as_flattened());
        let whole = self.rest.len() / (2 * FRAME) * 2 * FRAME;
        let packets = self.rest[..whole].chunks(2 * FRAME).enumerate().map(|(n, frame)| {
            let packet = encoder.encode(frame).map_err(Error::other)?;
            Ok((begins + lasts(n * FRAME), packet))
        });
        let packets = packets.collect::<Result<_>>()?;
        self.rest.drain(..whole);
        Ok(packets)
    }
}

#[cfg(test)]
mod tests {
    use st_beside::sound::begins_ns;

    use super::*;

    #[test]
    fn times_that_are_only_rounded_are_no_hole() {
        let mut voice = Voice::default();
        let mut begins = |at| voice.packets(at, &[[0.0; 2]; 1600]).unwrap()[0].0;
        assert_eq!(begins(0), 0);
        // 640 samples wait for the next ones.
        assert_eq!(begins(lasts(1600) + HOLE), lasts(1600) + HOLE - lasts(640));
        assert_eq!(begins(2 * lasts(1600)), 2 * lasts(1600) - lasts(320));
        let mut voice = Voice::default();
        voice.packets(0, &[[0.0; 2]; 1600]).unwrap();
        let at = lasts(1600) + HOLE + 1;
        assert_eq!(voice.packets(at, &[[0.0; 2]; 1600]).unwrap()[0].0, at);
    }

    #[test]
    fn each_packet_knows_when_its_sound_begins() {
        const FIRST: i64 = 53_961_000_000;
        let mut voice = Voice::default();
        let mut slot = |n: i64| {
            let packets = voice.packets(begins_ns(FIRST + n), &[[0.0; 2]; 1600]).unwrap();
            packets.into_iter().map(|(at, _)| (at - begins_ns(FIRST)).div_euclid(1000)).collect::<Vec<_>>()
        };
        // Three packets in two slots, in microseconds.
        let first: Vec<_> = (0..6).flat_map(&mut slot).collect();
        let evenly = |from: i64, packets: i64| (0..packets).map(|n| from + n * 20_000).collect::<Vec<_>>();
        let is_near = |has: &[i64], wanted: &[i64]| {
            has.len() == wanted.len() && has.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 1)
        };
        assert!(is_near(&first, &evenly(0, 10)), "{first:?}");
        // Two slots did not come. What was left from before them does not either.
        let after: Vec<_> = (8..11).flat_map(&mut slot).collect();
        assert!(is_near(&after, &evenly(8 * 100_000 / 3, 5)), "{after:?}");
    }
}
