use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use st_beside::reel::{Answer, Message};
use st_send::Packet;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{error, warn};

use crate::Error;
use crate::file::File;
use crate::space::{Disk, Space};

/// After an error the next file begins so much later. A broken disk would else get one with every key picture.
const PAUSE: Duration = Duration::from_secs(10);

/// So many pieces of the sound wait for the first picture, some two seconds of it.
const EARLY: usize = 100;

/// Writes what the engine says into files.
pub struct Writer<D> {
    space: Arc<Space<D>>,
    /// The width and the height of the pictures.
    size: (u32, u32),
    recording: Option<Recording>,
    /// Files that are not on the disk yet as a whole.
    ending: Vec<JoinHandle<()>>,
    /// How many files have ended.
    ended: u64,
    finished: Option<Arc<Finished>>,
}

/// Who wants to know of the last file that is complete.
struct Finished {
    tell: UnboundedSender<Answer>,
    /// Which one was told: the end of a long one can come after that of the next.
    last: Mutex<u64>,
}

impl Finished {
    fn tell(&self, number: u64, path: String) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let newest = number.max(*last);
        if std::mem::replace(&mut *last, newest) != newest {
            let _ = self.tell.send(Answer::Finished(path));
        }
    }
}

struct Recording {
    run: u64,
    /// What a decoder of the sound has to know.
    config: Vec<u8>,
    file: Option<File>,
    /// The last sound while there is no file: that of the first picture can come before it.
    early: VecDeque<Packet>,
    /// No file is begun before this time.
    pauses: Option<Instant>,
}

impl<D: Disk> Writer<D> {
    pub fn new(disk: D, size: (u32, u32)) -> Self {
        Self {
            space: Arc::new(Space::new(disk)),
            size,
            recording: None,
            ending: Vec::new(),
            ended: 0,
            finished: None,
        }
    }

    /// The last file that is complete, from now on, and nothing more once this is closed. It comes from the threads that
    /// wait for the disk.
    pub fn finished(&mut self) -> UnboundedReceiver<Answer> {
        let (tell, told) = unbounded_channel();
        self.finished = Some(Arc::new(Finished { tell, last: Mutex::default() }));
        told
    }

    /// How it stands with the disk, by a question that may wait for it.
    pub fn room(&self) -> impl Fn() -> Answer + Send + Clone + 'static {
        let space = Arc::clone(&self.space);
        move || Answer::Room(space.look())
    }

    /// Waits until more or less of the disk is to stay free.
    pub fn room_changed(&self) -> impl AsyncFn() + 'static {
        let space = Arc::clone(&self.space);
        async move || space.changed.notified().await
    }

    /// Does what the engine says, and gives what it has to know of the recording. It waits for the disk only when that has
    /// stood for many seconds.
    pub fn hear(&mut self, message: Message, now: Instant) -> Option<Answer> {
        match message {
            Message::Begin { run, config } => {
                self.end();
                let (file, early, pauses) = (None, VecDeque::new(), None);
                self.recording = Some(Recording { run, config, file, early, pauses });
                None
            }
            Message::Packet(packet) => self.write(packet, now),
            Message::End => {
                self.end();
                None
            }
            Message::Free(bytes) => {
                self.space.keep(bytes);
                None
            }
        }
    }

    /// Ends the recording, as whole as it is.
    pub fn end(&mut self) {
        if let Some(file) = self.recording.take().and_then(|recording| recording.file) {
            self.finish(file);
        }
    }

    /// The same, and waits until all of it is on the disk.
    pub fn close(mut self) {
        self.end();
        for ending in self.ending {
            if ending.join().is_err() {
                error!("the end of a file broke down");
            }
        }
    }

    fn write(&mut self, packet: Packet, now: Instant) -> Option<Answer> {
        let recording = self.recording.as_mut()?;
        let run = recording.run;
        let written = match recording.file {
            Some(_) => recording.go_on(&packet, &self.space),
            None => recording.begin(packet, &self.space, self.size, now).map(|()| None),
        };
        let file = match written {
            Ok(None) => return None,
            Ok(name) => {
                self.space.writes(name.clone());
                name
            }
            Err(e) => {
                warn!("recording {run} is not written: {e}");
                recording.pauses = Some(now + PAUSE);
                if let Some(file) = recording.file.take() {
                    self.finish(file);
                }
                None
            }
        };
        Some(Answer::File { run, name: file })
    }

    fn finish(&mut self, file: File) {
        self.ending.retain(|ending| !ending.is_finished());
        self.ended += 1;
        self.space.writes(None);
        let (space, finished, number) = (Arc::clone(&self.space), self.finished.clone(), self.ended);
        let tell = move |name: &str| match (space.path(name), finished) {
            (Ok(path), Some(finished)) => finished.tell(number, path),
            (Err(e), _) => error!("nobody knows where {name} is: {e}"),
            (_, None) => {}
        };
        match file.end(tell) {
            Ok(ending) => self.ending.push(ending),
            Err(e) => error!("nobody ends the file: {e}"),
        }
    }
}

impl Recording {
    /// Begins a file when this packet is one with which it can begin.
    fn begin<D: Disk>(
        &mut self,
        packet: Packet,
        space: &Arc<Space<D>>,
        size: (u32, u32),
        now: Instant,
    ) -> Result<(), Error> {
        let picture = match &packet {
            Packet::Picture(picture) if picture.is_key && self.pauses.is_none_or(|end| now >= end) => picture,
            Packet::Picture(_) => return Ok(()),
            Packet::Sound(_) => {
                if self.early.len() == EARLY {
                    self.early.pop_front();
                }
                self.early.push_back(packet);
                return Ok(());
            }
        };
        let file = self.file.insert(File::begin(space.begin()?, size, self.config.clone(), picture)?);
        file.put(&packet)?;
        self.early.drain(..).try_for_each(|sound| file.put(&sound))
    }

    /// Gives the name of the file once there is one.
    fn go_on(&mut self, packet: &Packet, space: &Space<impl Disk>) -> Result<Option<String>, Error> {
        let Some(file) = &mut self.file else { return Ok(None) };
        let name = file.begun()?;
        if file.is_begun() && matches!(packet, Packet::Picture(_)) {
            space.check()?;
        }
        file.put(packet)?;
        Ok(name)
    }
}
