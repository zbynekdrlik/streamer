use std::io;
use std::sync::Arc;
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
}

impl Disk for Folder {
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)> {
        Folder::begin(self, start_ns, ".mkv")
    }

    fn left(&self) -> io::Result<u64> {
        Folder::left(self)
    }
}

/// A disk on which something stays free, because others need it too.
pub struct Space<D> {
    disk: Arc<D>,
    /// So many bytes.
    kept: u64,
    room: Room,
}

impl<D: Disk> Space<D> {
    pub fn new(disk: D, kept: u64) -> Self {
        Self { disk: Arc::new(disk), kept, room: Room::default() }
    }

    /// Begins a file without waiting for it.
    pub fn begin(&mut self) -> Result<Coming, Error> {
        self.check()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Coming::new(Arc::clone(&self.disk), now.as_nanos() as i64)?)
    }

    /// Whether a recording may go on.
    pub fn check(&mut self) -> Result<(), Error> {
        self.room = self.room.then(self.disk.left()?, self.kept);
        match self.room {
            Room::Full(left) => Err(Error::Full(left)),
            Room::Away | Room::Free(_) => Ok(()),
        }
    }
}
