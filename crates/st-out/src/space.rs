use std::io;
use std::path::{PathBuf, absolute};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use recording_file::{Begun, Folder, Room};

use crate::Error;
use crate::coming::Coming;

/// Where the files go.
pub trait Disk: Send + Sync + 'static {
    /// Begins a file and tells its name, which has this time in it (ns since 1970).
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)>;

    /// The bytes that are left.
    fn left(&self) -> io::Result<u64>;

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

    fn path(&self, name: &str) -> io::Result<PathBuf> {
        absolute(Folder::path(self).join(name))
    }
}

/// A disk on which something stays free, because others need it too.
pub struct Space<D> {
    disk: D,
    /// So many bytes.
    kept: u64,
    room: Mutex<Room>,
}

impl<D: Disk> Space<D> {
    pub fn new(disk: D, kept: u64) -> Self {
        Self { disk, kept, room: Mutex::default() }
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

    /// So many bytes can still be recorded: none when the disk is away. It may wait for the disk.
    pub fn left(&self) -> u64 {
        self.disk.left().map_or(0, |left| left.saturating_sub(self.kept))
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
        *room = room.then(left, self.kept);
        match *room {
            Room::Full(left) => Err(Error::Full(left)),
            Room::Away | Room::Free(_) => Ok(()),
        }
    }
}
