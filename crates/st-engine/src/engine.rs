use std::sync::Arc;
use std::time::Duration;

use grid_source::{Slot, Tick};
use st_api::{
    BroadcastSent, Encoding, Inputs, Outputs, PicturesMade, RecordingWritten, Second, Settings, Signal,
    SourceId, StreamerApi,
};
use st_beside::pages::Wants;
use st_beside::reel::Room;
use st_beside::sound::{Heard, Sounds};
use st_beside::written::Writings;
use st_core::{News, Now, Wanted};
use st_desk::{Counts, Desk};
use st_send::{Packet, Queue, Sound};
use st_sound::{Aac, Frame, PICTURE, fade};
use tokio::sync::{mpsc, watch};
use tracing::error;
use wstack_state::Request;

use crate::packets::Packets;
use crate::shown::{Shown, Watcher};

/// A key picture comes at least every two seconds.
const KEY: u64 = 60;
pub const KEY_MS: u32 = 2000;

/// So many slots that were missed get their picture afterwards, 0.2 s. Another program that opens the card can hold up
/// everybody for half of that. Whoever keeps pictures until their turn has to have room for so many more.
pub const CATCHES_UP: u64 = 6;

/// So many requests are answered in a slot at most. The others wait for the next one, so that a flood of them does not
/// hold up the broadcast.
const REQUESTS: usize = 16;

/// Where the pictures and the sound come from.
pub trait Sources {
    /// A picture as it waits for its turn.
    type Picture: Clone;

    /// The picture for a slot, or the last one again. None as long as none has come. It is asked for every slot that gets
    /// a picture, also of a source that nobody sees.
    fn picture(&mut self, source: SourceId, slot: Slot) -> Option<Self::Picture>;

    /// How its pictures come.
    fn signal(&self, source: SourceId) -> Signal;

    /// The sound of a slot. Silence where there is none.
    fn sound(&mut self, source: SourceId, slot: Slot) -> [Frame; PICTURE];

    /// From this slot on the sound of the strih goes out so long after it was heard.
    fn goes_after(&mut self, sound_ms: u32, slot: Slot);

    /// Whether PRE and POST have an address. One without has no picture.
    fn has_pages(&mut self, there: [bool; 2]);

    /// What has come from the strih until now, and how. It is asked for every slot that gets a picture.
    fn inputs(&self) -> Inputs;
}

/// A way of what is encoded out of the engine.
pub struct Way<T> {
    /// What is encoded.
    pub queue: Arc<Queue>,
    /// The number of the broadcast or of the recording that is wanted, or none.
    pub wanted: watch::Sender<Option<u64>>,
    /// Such a number, and how it stands with it. Only the last word counts, however many there are.
    pub told: watch::Receiver<Option<(u64, T)>>,
}

impl<T: Clone> Way<T> {
    /// What was told since the last time.
    fn news(&mut self) -> Option<(u64, T)> {
        let told = self.told.borrow_and_update();
        told.has_changed().then(|| told.clone()).flatten()
    }

    fn want(&self, run: Option<u64>) {
        tell(&self.wanted, run);
    }
}

/// Only what is new.
fn tell<T: PartialEq>(to: &watch::Sender<T>, now: T) {
    to.send_if_modified(|last| {
        let is_new = *last != now;
        *last = now;
        is_new
    });
}

/// How many whole hours of a broadcast with so many bits a second are in so many bytes.
fn hours(bytes: u64, bits: u32) -> u32 {
    let hour = (u64::from(bits) * 3600 / 8).max(1);
    (bytes / hour).try_into().unwrap_or(u32::MAX)
}

/// Where all that is made goes. The broadcast and the recording are the same bits.
pub struct Out {
    /// `st_send::broadcast` is at its other end, and says whether it goes out.
    pub air: Way<bool>,
    /// `st_beside::reel::offer` is at its other end, and names the file that is written.
    pub reel: Way<Option<String>>,
    /// How it stands with the disk of the recordings. None while nobody knows it.
    pub room: watch::Receiver<Option<Room>>,
    /// The whole path of the last file that is complete.
    pub finished: watch::Receiver<Option<String>>,
    /// How many bytes of that disk stay free, for `st_beside::reel::offer`. See [`keeps_free`].
    pub free: watch::Sender<u64>,
    /// Which pages PRE and POST are, for `st_beside::pages::serve`. See [`wants`].
    pub pages: watch::Sender<Wants>,
    /// `st_beside::serve` is at its other end.
    pub sounds: Sounds,
    /// All that is encoded, for whoever shows it. `st_beside::serve` is at its other end, too.
    pub writings: Writings,
    /// Where the broadcast goes, with the name that it has there. They are told of it.
    pub to: Arc<str>,
    /// So many slots after its own one what a slot has goes out. Whoever takes it live is told of that one.
    pub late: u64,
    /// How wide and how high the picture is.
    pub size: (u32, u32),
    /// How many bits a second the picture and the sound together have.
    pub bits: u32,
    /// What whoever asks for it is told of how all of it is encoded.
    pub encoding: Encoding,
}

impl Out {
    /// For whoever encodes.
    pub fn packets(&self) -> Packets {
        Packets {
            queues: [Arc::clone(&self.air.queue), Arc::clone(&self.reel.queue)],
            writings: self.writings.clone(),
            wanted: self.air.wanted.subscribe(),
            to: Arc::clone(&self.to),
        }
    }
}

/// What the settings say of the disk of the recordings.
pub fn keeps_free(desk: &Desk) -> u64 {
    u64::from(desk.settings().keep_free_gb) * 1_000_000_000
}

/// What the settings say of PRE and POST.
pub fn wants(desk: &Desk) -> Wants {
    let Settings { pre, post, .. } = desk.settings();
    Wants { addresses: [pre.clone(), post.clone()], reloads: desk.reloads() }
}

/// What each source has in a slot, in the order of [`SourceId::ALL`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pictures<P>(pub [P; SourceId::ALL.len()]);

impl<P> Pictures<P> {
    /// The place of a source. The rules know no other ones.
    pub fn place(source: SourceId) -> usize {
        SourceId::ALL.iter().position(|it| *it == source).unwrap_or_default()
    }

    pub fn of(&self, source: SourceId) -> &P {
        &self.0[Self::place(source)]
    }
}

/// Makes the picture of the broadcast and encodes it. What is encoded goes into the queues by itself.
pub trait Maker<P> {
    /// `number` is that of the picture in the broadcast, which goes by `shown`, and `slot` is the one in which it goes
    /// out. The preview and the other sources are only for who works here. A source without a picture is black. After an
    /// error it is of no use any more.
    fn make(
        &mut self,
        number: i64,
        slot: Slot,
        sources: Pictures<Option<P>>,
        shown: Shown<SourceId>,
        preview: SourceId,
        is_key: bool,
    ) -> anyhow::Result<()>;

    /// How long it takes now until a picture is drawn and encoded. None while nobody knows it.
    fn takes(&self) -> Option<Duration>;

    /// The last minute of what it made.
    fn seconds(&self) -> Vec<Second>;
}

/// What is counted, for whoever asks for it.
struct Counted<'a, S, M> {
    sources: &'a S,
    maker: &'a M,
    out: &'a Out,
    since_ms: u64,
    pictures: PicturesMade,
    outages: u32,
}

impl<S: Sources, M: Maker<S::Picture>> Counts for Counted<'_, S, M> {
    fn inputs(&self) -> Inputs {
        self.sources.inputs()
    }

    fn outputs(&self) -> Outputs {
        let Out { air, reel, room, size: (width, height), encoding, .. } = self.out;
        let (width, height, room) = (*width, *height, *room.borrow());
        let takes_ms = self.maker.takes().map(|takes| (takes.as_secs_f64() * 1000.0).round() as u32);
        Outputs {
            since_ms: self.since_ms,
            pictures: PicturesMade { takes_ms, ..self.pictures },
            seconds: self.maker.seconds(),
            encoding: Some(encoding.clone()),
            broadcast: BroadcastSent {
                width,
                height,
                bytes: air.queue.taken(),
                left_out: air.queue.left_out(),
                outages: self.outages,
                waits_ms: (air.queue.waiting() * 100 / 3) as u32,
            },
            recording: RecordingWritten {
                bytes: room.and_then(|room| room.file),
                free_bytes: room.and_then(|room| room.free),
                left_out: reel.queue.left_out(),
            },
            // Others know how these go.
            ndi: None,
            back: None,
        }
    }
}

pub struct Engine<S, M> {
    desk: Desk,
    requests: mpsc::Receiver<Request<StreamerApi>>,
    sources: S,
    maker: M,
    aac: Aac,
    packets: Packets,
    out: Out,
    watcher: Watcher,
    /// The number of the first picture, and when it was made.
    first: i64,
    began: Option<Now>,
    /// The slots since then. Also when the clock is set, it goes on by one for each.
    passed: u64,
    /// Pictures since the last key picture.
    since_key: u64,
    /// So many slots were missed before the last one.
    missed: u64,
    pictures: PicturesMade,
    /// The broadcast that goes out now, and how often one went out no more.
    goes_out: Option<u64>,
    outages: u32,
    /// The settings that everybody was told, and how many times both pages were to be loaded anew.
    settled: Option<(Settings, [u32; 2])>,
}

impl<S: Sources, M: Maker<S::Picture>> Engine<S, M> {
    /// The broadcast is counted from the picture `first` on.
    pub fn new(
        desk: Desk,
        requests: mpsc::Receiver<Request<StreamerApi>>,
        sources: S,
        maker: M,
        bits: u32,
        first: i64,
        out: Out,
    ) -> anyhow::Result<Self> {
        let aac = Aac::new(bits, first * PICTURE as i64)?;
        let packets = out.packets();
        let watcher = Watcher::default();
        Ok(Self {
            desk,
            requests,
            sources,
            maker,
            aac,
            packets,
            out,
            watcher,
            first,
            began: None,
            passed: 0,
            since_key: KEY,
            missed: 0,
            pictures: PicturesMade::default(),
            goes_out: None,
            outages: 0,
            settled: None,
        })
    }

    /// What a decoder of the sound has to know first.
    pub fn config(&self) -> &[u8] {
        self.aac.config()
    }

    /// Makes one slot of the broadcast, and before it those that were missed. Says how many of them have only their sound,
    /// because there was no time for their pictures.
    pub fn beat(&mut self, tick: Tick, now: Now) -> anyhow::Result<u64> {
        // On a computer that is too slow, the pictures of missed slots only make it miss more. So it goes on with them
        // only as long as that gets better.
        let gets_better = self.missed == 0 || tick.missed < self.missed;
        let afterwards = if gets_better { CATCHES_UP } else { 0 };
        self.missed = tick.missed;
        let began = *self.began.get_or_insert(now);
        let left_out = self.pictures.left_out;
        // They are over, so neither the time nor a command from after them changes anything in them.
        for missed in (1..=tick.missed).rev() {
            let shown = self.watcher.next(self.desk.state());
            let slot = tick.slot.back(missed);
            if missed <= afterwards {
                self.picture(shown, slot)?;
                self.pictures.late += 1;
            } else {
                self.since_key += 1;
                self.pictures.left_out += 1;
                self.pictures.left_out_at_ms = Some(now.wall_ms);
            }
            self.sound(shown, slot);
            self.passed += 1;
        }
        // The rules go by the time of the slots. A thread that was woken late would else end a fade before the slots
        // that it missed, because only the next tick tells of them.
        let now = Now { run_ms: began.run_ms + self.passed * 100 / 3, ..now };
        let (sources, maker, out, pictures) = (&self.sources, &self.maker, &self.out, self.pictures);
        let counted =
            Counted { sources, maker, out, since_ms: began.wall_ms, pictures, outages: self.outages };
        for _ in 0..REQUESTS {
            let Ok(request) = self.requests.try_recv() else { break };
            self.desk.serve(request, now, &counted);
        }
        if self.pictures.left_out > left_out {
            self.desk.hear(News::LeftOut, now);
        }
        if let Some((run, is_connected)) = self.out.air.news() {
            let before = std::mem::replace(&mut self.goes_out, is_connected.then_some(run));
            self.outages += u32::from(before == Some(run) && !is_connected);
            self.desk.hear(News::Connected { run, is_connected }, now);
        }
        if let Some((run, file)) = self.out.reel.news() {
            self.desk.hear(News::Recorded { run, file }, now);
        }
        if self.out.room.has_changed().unwrap_or_default() {
            let room = *self.out.room.borrow_and_update();
            let hours = |room: Room| hours(room.left, self.out.bits);
            self.desk.hear(News::Room(room.map(hours)), now);
        }
        if self.out.finished.has_changed().unwrap_or_default()
            && let Some(path) = self.out.finished.borrow_and_update().clone()
        {
            self.desk.hear(News::Finished(path), now);
        }
        self.desk.step(now);
        self.settle(tick.slot);
        let Wanted { broadcast, recording, .. } = self.desk.wanted();
        self.out.air.want(broadcast.on.then_some(broadcast.run));
        self.out.reel.want(recording.on.then_some(recording.run));
        let shown = self.watcher.next(self.desk.state());
        self.picture(shown, tick.slot)?;
        for source in SourceId::ALL {
            self.desk.hear(News::Signal(source, self.sources.signal(source)), now);
        }
        let sound = self.sources.inputs().sound.map_or(Signal::Off, |it| it.signal);
        self.desk.hear(News::Sound(sound), now);
        self.sound(shown, tick.slot);
        self.passed += 1;
        Ok(tick.missed.saturating_sub(afterwards))
    }

    /// Tells everybody the settings when they are other ones than before. They hold from this slot on.
    fn settle(&mut self, slot: Slot) {
        let (settings, reloads) = (self.desk.settings(), self.desk.reloads());
        if self.settled.as_ref().is_some_and(|(before, times)| before == settings && *times == reloads) {
            return;
        }
        self.sources.goes_after(settings.sound_ms, slot);
        self.sources.has_pages([&settings.pre, &settings.post].map(|address| !address.is_empty()));
        tell(&self.out.free, keeps_free(&self.desk));
        tell(&self.out.pages, wants(&self.desk));
        self.settled = Some((settings.clone(), reloads));
    }

    fn picture(&mut self, shown: Shown<SourceId>, slot: Slot) -> anyhow::Result<()> {
        let st_api::State { program, preview, .. } = *self.desk.state();
        // TEST is work that nobody needs in a service, and a page shows its picture only then as well. While it fades
        // away the preview can be another one.
        let is_there = |source| source != SourceId::Test || [program, preview, shown.first].contains(&source);
        let pictures = Pictures(
            SourceId::ALL
                .map(|source| is_there(source).then(|| self.sources.picture(source, slot)).flatten()),
        );
        // Both are asked, because each says it once.
        let is_wanted = self.out.air.queue.wants_key() | self.out.reel.queue.wants_key();
        let is_key = is_wanted || self.since_key >= KEY;
        self.since_key = if is_key { 1 } else { self.since_key + 1 };
        let goes_out = slot.later(self.out.late);
        self.maker.make(self.first + self.passed as i64, goes_out, pictures, shown, preview, is_key)?;
        self.pictures.made += 1;
        Ok(())
    }

    fn sound(&mut self, shown: Shown<SourceId>, slot: Slot) {
        let Shown { first, fade: over } = shown.map(|source| self.sources.sound(source, slot));
        let sound = match over {
            None => first,
            Some(over) => fade(&first, &over.to, over.passed, over.all),
        };
        // While nobody listens, nobody asks for the sound of the preview.
        if self.out.sounds.receiver_count() > 0 {
            let preview = self.sources.sound(self.desk.state().preview, slot);
            let goes_out = slot.later(self.out.late).0 as i64;
            let heard = Heard { slot: goes_out, program: sound.into(), preview: preview.into() };
            // The last one may have left just now.
            let _ = self.out.sounds.send(Arc::new(heard));
        }
        for packet in self.aac.write(&sound) {
            match packet {
                Ok(st_sound::Packet { at, data }) => self.packets.put(Packet::Sound(Sound { at, data })),
                Err(e) => error!("a piece of the sound is missing: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_takes_only_whole_hours() {
        // 8.694 GB an hour.
        assert_eq!(
            [8_693_999_999, 8_694_000_000, 100_000_000_000].map(|left| hours(left, 19_320_000)),
            [0, 1, 11]
        );
        assert_eq!(hours(u64::MAX, 0), u32::MAX);
    }
}
