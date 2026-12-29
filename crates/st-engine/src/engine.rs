use std::sync::Arc;

use grid_source::{Slot, Tick};
use st_api::{Inputs, Signal, SourceId, StreamerApi};
use st_core::{News, Now};
use st_desk::Desk;
use st_send::{Packet, Queue, Sound};
use st_sound::{Aac, Frame, PICTURE, fade};
use tokio::sync::mpsc;
use tracing::error;
use wstack_state::Request;

use crate::shown::{Shown, Watcher};

/// A key picture comes at least every two seconds.
const KEY: u64 = 60;

/// Where the pictures and the sound come from.
pub trait Sources {
    /// A picture as it waits for its turn.
    type Picture;

    /// The picture for a slot, or the last one again. None as long as none has come. It is asked for every slot that gets
    /// a picture, also of a source that nobody sees.
    fn picture(&mut self, source: SourceId, slot: Slot) -> Option<Self::Picture>;

    /// How its pictures come.
    fn signal(&self, source: SourceId) -> Signal;

    /// The sound of a slot. Silence where there is none.
    fn sound(&mut self, source: SourceId, slot: Slot) -> [Frame; PICTURE];

    /// What has come from the strih until now.
    fn inputs(&self) -> Inputs;
}

/// Makes the picture of the broadcast and encodes it. What is encoded goes into the queue by itself.
pub trait Maker<P> {
    /// `number` is that of the picture in the broadcast. A source without a picture is black. After an error it is of
    /// no use any more.
    fn make(&mut self, number: i64, shown: Shown<Option<P>>, is_key: bool) -> anyhow::Result<()>;
}

pub struct Engine<S, M> {
    desk: Desk,
    requests: mpsc::Receiver<Request<StreamerApi>>,
    sources: S,
    maker: M,
    aac: Aac,
    queue: Arc<Queue>,
    watcher: Watcher,
    /// The number of the first picture, and when it was made.
    first: i64,
    began_ms: Option<u64>,
    /// The slots since then. Also when the clock is set, it goes on by one for each.
    passed: u64,
    /// Pictures since the last key picture.
    since_key: u64,
}

impl<S: Sources, M: Maker<S::Picture>> Engine<S, M> {
    /// `aac` begins with the sound of the picture `first`, and what it makes goes into `queue`.
    pub fn new(
        desk: Desk,
        requests: mpsc::Receiver<Request<StreamerApi>>,
        sources: S,
        maker: M,
        bits: u32,
        first: i64,
        queue: Arc<Queue>,
    ) -> anyhow::Result<Self> {
        let aac = Aac::new(bits, first * PICTURE as i64)?;
        let watcher = Watcher::default();
        Ok(Self {
            desk,
            requests,
            sources,
            maker,
            aac,
            queue,
            watcher,
            first,
            began_ms: None,
            passed: 0,
            since_key: KEY,
        })
    }

    /// What a decoder of the sound has to know first.
    pub fn config(&self) -> &[u8] {
        self.aac.config()
    }

    /// Makes one slot of the broadcast. Those that were missed before it get their sound, but no picture.
    pub fn beat(&mut self, tick: Tick, now: Now) -> anyhow::Result<()> {
        // They are over, so neither the time nor a command from after them changes anything in them.
        for missed in (1..=tick.missed).rev() {
            let shown = self.watcher.next(self.desk.state());
            self.sound(shown, tick.slot.back(missed));
            self.passed += 1;
            self.since_key += 1;
        }
        // The rules go by the time of the slots. A thread that was woken late would else end a fade before the slots
        // that it missed, because only the next tick tells of them.
        let began_ms = *self.began_ms.get_or_insert(now.run_ms);
        let now = Now { run_ms: began_ms + self.passed * 100 / 3, ..now };
        while let Ok(request) = self.requests.try_recv() {
            self.desk.serve(request, now, || self.sources.inputs());
        }
        self.desk.step(now);
        let shown = self.watcher.next(self.desk.state());
        self.picture(shown, tick.slot, now)?;
        self.sound(shown, tick.slot);
        self.passed += 1;
        Ok(())
    }

    fn picture(&mut self, shown: Shown<SourceId>, slot: Slot, now: Now) -> anyhow::Result<()> {
        let mut pictures = SourceId::ALL.map(|source| (source, self.sources.picture(source, slot)));
        for source in SourceId::ALL {
            self.desk.hear(News::Signal(source, self.sources.signal(source)), now);
        }
        // The two sources of a fade are never the same.
        let shown = shown.map(|wanted| {
            let found = pictures.iter_mut().find(|(source, _)| *source == wanted);
            found.and_then(|(_, picture)| picture.take())
        });
        let is_key = self.queue.wants_key() || self.since_key >= KEY;
        self.since_key = if is_key { 1 } else { self.since_key + 1 };
        self.maker.make(self.first + self.passed as i64, shown, is_key)
    }

    fn sound(&mut self, shown: Shown<SourceId>, slot: Slot) {
        let Shown { first, fade: over } = shown.map(|source| self.sources.sound(source, slot));
        let sound = match over {
            None => first,
            Some(over) => fade(&first, &over.to, over.passed, over.all),
        };
        for packet in self.aac.write(&sound) {
            match packet {
                Ok(st_sound::Packet { at, data }) => self.queue.put(Packet::Sound(Sound { at, data })),
                Err(e) => error!("a piece of the sound is missing: {e}"),
            }
        }
    }
}
