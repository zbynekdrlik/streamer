use std::io;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};

use recording_file::{Codec, Film, Head, Later, SAMPLES, Sound, Writing};
use st_send::{Packet, Picture};
use tracing::{error, info};

use crate::Error;
use crate::coming::Coming;

/// Pictures in a second.
const RATE: NonZeroU32 = NonZeroU32::new(30).unwrap();
/// Places of the sound for a picture.
const PICTURE: i64 = 1600;
const SECOND: i64 = 1_000_000_000;

/// A file that is being written.
pub struct File {
    /// Its name, as soon as the disk has begun it.
    begins: Receiver<Result<String, Error>>,
    name: Option<String>,
    film: Film,
    writing: Writing,
    /// The number of its first picture in the broadcast.
    first: i64,
}

impl File {
    /// `first` is a key picture, which is not in the file yet. `config` is what a decoder of the sound has to know.
    pub fn begin(
        Coming { start_ns, file, begins }: Coming,
        (width, height): (u32, u32),
        config: Vec<u8>,
        first: &Picture,
    ) -> Result<Self, Error> {
        let (later, writing) = Later::new(file, Arc::default())?;
        let sound = Sound::Aac { config };
        let head = Head { codec: Codec::H264, width, height, rate: RATE, sound, start_ns, time_code: None };
        let film = Film::begin(later, &head, &first.data)?;
        Ok(Self { begins, name: None, film, writing, first: first.slot })
    }

    /// Its name, once, when the disk has begun it.
    pub fn begun(&mut self) -> Result<Option<String>, Error> {
        let Ok(name) = self.begins.try_recv() else { return Ok(None) };
        self.name = Some(name?);
        Ok(self.name.clone())
    }

    pub fn is_begun(&self) -> bool {
        self.name.is_some()
    }

    pub fn put(&mut self, packet: &Packet) -> Result<(), Error> {
        match packet {
            Packet::Picture(picture) => {
                let at = (picture.slot - self.first) * SECOND / i64::from(RATE.get());
                self.film.picture(at, picture.is_key, &picture.data)?;
            }
            Packet::Sound(sound) => {
                let at = (sound.at - self.first * PICTURE) * SECOND / i64::from(SAMPLES);
                self.film.sound(at, sound.data.clone())?;
            }
        }
        Ok(())
    }

    /// Writes the index. A thread of its own waits for the disk, and gives `tell` the name when the file is complete.
    pub fn end(self, tell: impl FnOnce(&str) + Send + 'static) -> io::Result<JoinHandle<()>> {
        let Self { begins, name, film, writing, .. } = self;
        thread::Builder::new().name("end".into()).spawn(move || {
            // Also after an error: what is there is worth to be on the disk.
            let ended = film.end().map_err(Error::from);
            let ended = ended.and(writing.end().map_err(Error::from));
            let name = match (name, begins.recv()) {
                (Some(name), _) | (None, Ok(Ok(name))) => name,
                (None, Ok(Err(e))) => return error!("a recording has no file: {e}"),
                // It is known already.
                (None, Err(_)) => return,
            };
            match ended {
                Ok(()) => {
                    info!("{name} is complete");
                    tell(&name);
                }
                Err(e) => error!("{name} is not complete: {e}"),
            }
        })
    }
}
