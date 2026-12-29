use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use recording_file::{Begun, Folder, Room};

use crate::Error;

/// Where the files go.
pub trait Disk {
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
    disk: D,
    /// So many bytes.
    kept: u64,
    room: Room,
}

impl<D: Disk> Space<D> {
    pub fn new(disk: D, kept: u64) -> Self {
        Self { disk, kept, room: Room::default() }
    }

    /// Begins a file now, and gives this time and the name too.
    pub fn begin(&mut self) -> Result<(Begun, i64, String), Error> {
        self.check()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let start_ns = now.as_nanos() as i64;
        let (begun, name) = self.disk.begin(start_ns)?;
        Ok((begun, start_ns, name))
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
