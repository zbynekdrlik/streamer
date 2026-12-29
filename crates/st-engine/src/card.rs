//! The broadcast made on the graphics card. CI has none that encodes, so `tests/card.rs` is run by hand.

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, ensure};
use card_encode::vulkan::EncodeError;
use st_card::{Both, Encoded, Encoder, Held, Shelf};
use st_picture::{Picture, Share, Size};
use st_send::{Packet, Queue};
use tracing::error;

use crate::engine::Maker;
use crate::shown::{Fade, Shown};

/// So long the thread of the packets waits at once.
const TURN: Duration = Duration::from_secs(1);

/// Draws and encodes, and a thread of its own takes what is encoded to the queue.
pub struct OnCard {
    // It goes first, and that ends the thread.
    encoder: Encoder,
    taking: Taking,
    black: Held,
}

impl OnCard {
    /// For sources of this size and a broadcast with so many bits a second.
    pub fn new(both: &Both, size: Size, bits: u32, queue: Arc<Queue>) -> anyhow::Result<Self> {
        let (y, c) = (vec![16; size.width() * size.height()], vec![128; size.width() / 2 * size.height()]);
        let black = Shelf::new(both.card(), size, 1)?.keep(&Picture::new(size, &y, &c, &c)?)?;
        let (encoder, encoded) = both.encoder(size, bits)?;
        let taking = thread::Builder::new().name("packets".into()).spawn(move || take(encoded, &queue))?;
        Ok(Self { encoder, taking: Taking(Some(taking)), black })
    }
}

impl Maker<Held> for OnCard {
    fn make(&mut self, number: i64, shown: Shown<Option<Held>>, is_key: bool) -> anyhow::Result<()> {
        ensure!(self.taking.goes_on(), "nobody takes the encoded pictures any more");
        let Shown { first, fade } = shown.map(|picture| picture.unwrap_or_else(|| self.black.clone()));
        let fade = fade.map(|Fade { to, passed, all }| (to, Share::of(passed, all)));
        let made = self.encoder.make(number, st_card::Shown { first, fade }, is_key);
        made.with_context(|| format!("picture {number}"))
    }
}

/// Until the encoder is gone.
fn take(mut encoded: Encoded, queue: &Queue) {
    loop {
        match encoded.next(TURN) {
            Ok(Some(packet)) => {
                let (slot, is_key, data) = (packet.grid_ns, packet.key, packet.data);
                queue.put(Packet::Picture(st_send::Picture { slot, is_key, data }));
            }
            Ok(None) => {}
            Err(EncodeError::Ended) => return,
            Err(e) => return error!("the card does not encode any more: {e}"),
        }
    }
}

struct Taking(Option<JoinHandle<()>>);

impl Taking {
    fn goes_on(&self) -> bool {
        self.0.as_ref().is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Taking {
    /// A program that ends while this thread lets go of the card can crash in the driver.
    fn drop(&mut self) {
        if self.0.take().is_some_and(|thread| thread.join().is_err()) {
            error!("the thread of the packets broke down");
        }
    }
}
