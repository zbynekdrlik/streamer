//! The broadcast made on the graphics card. CI has none that encodes, so `tests/card.rs` is run by hand.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, ensure};
use card_encode::vulkan::EncodeError;
use grid_source::Slot;
use st_api::{Second, SourceId};
use st_beside::sight::Sights;
use st_card::{Both, Encoded, Encoder, Held, Offer, Shelf};
use st_picture::{Picture, Seen, Share, Size};
use st_send::{Packet, Queue};
use tracing::error;

use crate::engine::{Maker, Pictures};
use crate::shown::{Fade, Shown};
use crate::sight::Painter;
use crate::takes::Takes;

/// So long the thread of the packets waits at once.
const TURN: Duration = Duration::from_secs(1);

/// Draws and encodes, and a thread of its own takes what is encoded to the queues.
pub struct OnCard {
    // It goes first, and that ends the thread.
    encoder: Encoder,
    taking: Taking,
    /// The small picture for the page. The broadcast goes on without it.
    page: Option<Offer>,
    /// The picture for the network. The broadcast goes on without it, too.
    network: Option<Painter<Held>>,
    black: Held,
    /// The number of the picture that was made last.
    last: Option<i64>,
}

impl OnCard {
    /// For sources of this size and a broadcast with so many bits a second.
    pub fn new(
        both: &Both,
        size: Size,
        bits: u32,
        queues: [Arc<Queue>; 2],
        page: Option<Offer>,
        sights: Option<Sights>,
    ) -> anyhow::Result<Self> {
        let (y, c) = (vec![16; size.width() * size.height()], vec![128; size.width() / 2 * size.height()]);
        let black = Shelf::new(both.card(), size, 1)?.keep(&Picture::new(size, &y, &c, &c)?)?;
        let (encoder, encoded) = both.encoder(size, bits)?;
        let taking = Taking::start(encoded, queues)?;
        let network = sights.map(Painter::start).transpose()?;
        Ok(Self { encoder, taking, page, network, black, last: None })
    }

    fn show(&mut self, sources: Pictures<Held>, seen: &Seen) {
        let Some(page) = self.page.as_mut().filter(|page| page.is_seen()) else { return };
        let due = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos() as i64);
        if let Err(e) = page.show(sources.0, seen, due) {
            error!("the page has no picture any more: {e}");
            // Its end waits for the card, and the broadcast does not.
            let page = self.page.take();
            thread::spawn(move || drop(page));
        }
    }
}

impl Maker<Held> for OnCard {
    fn make(
        &mut self,
        number: i64,
        slot: Slot,
        sources: Pictures<Option<Held>>,
        shown: Shown<SourceId>,
        preview: SourceId,
        is_key: bool,
    ) -> anyhow::Result<()> {
        ensure!(self.taking.goes_on(), "nobody takes the encoded pictures any more");
        // The page's pictures are encoded on the same card. It gets none while the last one of the broadcast is not done.
        let is_in_time = self.last.replace(number).is_none_or(|last| self.taking.has(last));
        let sources = Pictures(sources.0.map(|picture| picture.unwrap_or_else(|| self.black.clone())));
        let share = |fade: &Fade<_>| Share::of(fade.passed, fade.all);
        let Shown { first, fade } = shown;
        let out = st_card::Shown {
            first: sources.of(first).clone(),
            fade: fade.map(|fade| (sources.of(fade.to).clone(), share(&fade))),
        };
        self.taking.done.takes().begins(number, Instant::now());
        let made = self.encoder.make(number, out, is_key);
        made.with_context(|| format!("picture {number}"))?;
        // The broadcast comes first.
        if let Some(network) = &self.network {
            network.show(slot, sources.of(first), fade.map(|fade| (sources.of(fade.to), share(&fade))));
        }
        if is_in_time {
            let place = Pictures::<Held>::place;
            let fade = fade.map(|fade| (place(fade.to), share(&fade)));
            self.show(sources, &Seen { first: place(first), fade, preview: place(preview) });
        }
        Ok(())
    }

    fn takes(&self) -> Option<Duration> {
        self.taking.done.takes().mean()
    }

    fn seconds(&self) -> Vec<Second> {
        self.taking.done.takes().seconds()
    }
}

/// What the thread of the packets says.
struct Done {
    /// The number of the last picture.
    newest: AtomicI64,
    takes: Mutex<Takes>,
}

impl Done {
    fn takes(&self) -> MutexGuard<'_, Takes> {
        self.takes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Until the encoder is gone.
fn take(mut encoded: Encoded, queues: &[Arc<Queue>], done: &Done) {
    loop {
        match encoded.next(TURN) {
            Ok(Some(packet)) => {
                let (slot, is_key, data) = (packet.grid_ns, packet.key, packet.data);
                done.newest.store(slot, Ordering::Relaxed);
                done.takes().is_done(slot, Instant::now(), data.len());
                let packet = Packet::Picture(st_send::Picture { slot, is_key, data });
                queues.iter().for_each(|queue| queue.put(packet.clone()));
            }
            Ok(None) => {}
            Err(EncodeError::Ended) => return,
            Err(e) => return error!("the card does not encode any more: {e}"),
        }
    }
}

/// The thread that takes the packets.
struct Taking {
    /// Always there until the end.
    thread: Option<JoinHandle<()>>,
    done: Arc<Done>,
}

impl Taking {
    fn start(encoded: Encoded, queues: [Arc<Queue>; 2]) -> std::io::Result<Self> {
        let done = Arc::new(Done { newest: AtomicI64::new(i64::MIN), takes: Mutex::default() });
        let theirs = Arc::clone(&done);
        let thread = thread::Builder::new().name("packets".into());
        let thread = thread.spawn(move || take(encoded, &queues, &theirs))?;
        Ok(Self { thread: Some(thread), done })
    }

    fn goes_on(&self) -> bool {
        self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }

    /// Whether the picture with this number is encoded.
    fn has(&self, number: i64) -> bool {
        self.done.newest.load(Ordering::Relaxed) >= number
    }
}

impl Drop for Taking {
    /// A program that ends while this thread lets go of the card can crash in the driver.
    fn drop(&mut self) {
        if self.thread.take().is_some_and(|thread| thread.join().is_err()) {
            error!("the thread of the packets broke down");
        }
    }
}
