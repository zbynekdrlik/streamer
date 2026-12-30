use std::path::{PathBuf, absolute};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use recording_file::{Begun, Folder, Room};
use st_beside::reel;
use tokio::sync::Notify;

use crate::Error;
use crate::coming::Coming;

/// Where the files go.
pub trait Disk: Send + Sync + 'static {
    /// Begins a file and tells its name, which has this time in it (ns since 1970).
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)>;

    /// The bytes that are left.
    fn left(&self) -> io::Result<u64>;

    /// How long the file with this name is by now.
    fn length(&self, name: &str) -> io::Result<u64>;

    /// The whole path of a file with this name.
    fn path(&self, name: &str) -> io::Result<PathBuf>;
}

impl Disk for Folder {
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)> {
        Folder::begin(self, start_ns, ".mkv")
    }

    fn left(&self) -> io::Result<u64> {
        Folder::left(self)
    }

    fn length(&self, name: &str) -> io::Result<u64> {
        Ok(fs::metadata(Folder::path(self).join(name))?.len())
    }

    fn path(&self, name: &str) -> io::Result<PathBuf> {
        absolute(Folder::path(self).join(name))
    }
}

/// A disk on which something stays free, because others need it too.
pub struct Space<D> {
    disk: D,
    /// So many bytes.
    kept: AtomicU64,
    /// Another amount is to stay free, and so the room is another one.
    pub changed: Notify,
    room: Mutex<Room>,
    /// The name of the file that is written now.
    written: Mutex<Option<String>>,
}

impl<D: Disk> Space<D> {
    /// Nothing has to stay free until somebody says it.
    pub fn new(disk: D) -> Self {
        Self {
            disk,
            kept: AtomicU64::default(),
            changed: Notify::new(),
            room: Mutex::default(),
            written: Mutex::default(),
        }
    }

    /// So many bytes stay free from now on.
    pub fn keep(&self, bytes: u64) {
        if self.kept.swap(bytes, Ordering::Relaxed) != bytes {
            self.changed.notify_one();
        }
    }

    /// Begins a file without waiting for it.
    pub fn begin(self: &Arc<Self>) -> io::Result<Coming> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let (start_ns, space) = (now.as_nanos() as i64, Arc::clone(self));
        Coming::new(start_ns, move || {
            space.check()?;
            Ok(space.disk.begin(start_ns)?)
        })
    }

    /// Notes which file is written from now on, or that none is.
    pub fn writes(&self, name: Option<String>) {
        *self.written.lock().unwrap_or_else(PoisonError::into_inner) = name;
    }

    /// How it stands with the disk. When it is away, nothing fits. This may wait for the disk.
    pub fn look(&self) -> reel::Room {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let free = self.disk.left().ok();
        let file = written.and_then(|name| self.disk.length(&name).ok());
        let kept = self.kept.load(Ordering::Relaxed);
        reel::Room { left: free.unwrap_or(0).saturating_sub(kept), free, file }
    }

    /// The whole path of a file with this name.
    pub fn path(&self, name: &str) -> io::Result<String> {
        Ok(self.disk.path(name)?.to_string_lossy().into_owned())
    }

    /// Whether a recording may go on. While one is written this waits for no disk of this computer: what it needs is in
    /// the memory then.
    pub fn check(&self) -> Result<(), Error> {
        let left = self.disk.left()?;
        let mut room = self.room.lock().unwrap_or_else(PoisonError::into_inner);
        *room = room.then(left, self.kept.load(Ordering::Relaxed));
        match *room {
            Room::Full(left) => Err(Error::Full(left)),
            Room::Away | Room::Free(_) => Ok(()),
        }
    }
}
