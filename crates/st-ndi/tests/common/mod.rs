//! The engine's side.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ndi_output::{Grid, Slot};
use st_beside::sight::{Seen, Sights, sights};
use st_beside::sound::{Heard, Sounds, sounds};
use st_beside::{Live, Said, serve};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::runtime::Runtime;
use tokio::task::JoinSet;

pub const LIMIT: Duration = Duration::from_secs(20);

pub fn grid() -> Grid {
    Grid::new(NonZeroU32::new(30).unwrap())
}

pub fn now() -> Slot {
    grid().slot_at(ndi_now())
}

/// In 100 ns since 1970.
pub fn ndi_now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos() as u64 / 100
}

/// What each slot shows and sounds like.
pub fn grey(slot: u64) -> u8 {
    100 + (slot % 100) as u8
}

pub fn level(slot: u64) -> f32 {
    (1 + slot % 100) as f32 / 256.0
}

/// The engine, which can go and come back.
pub struct Engine {
    pub sights: Sights,
    pub sounds: Sounds,
    /// Both sockets are served as long as this is there.
    _serves: JoinSet<()>,
    size: (u32, u32),
}

pub struct Rig {
    pub folder: TempDir,
    pub runtime: Runtime,
}

impl Rig {
    pub fn new() -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        Self { folder: tempfile::tempdir().unwrap(), runtime }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn engine(&self, size: (u32, u32)) -> Engine {
        let _inside = self.runtime.enter();
        let mut serves = JoinSet::new();
        fn begin<T: Said + Send + Sync + 'static>(serves: &mut JoinSet<()>, path: PathBuf, live: Live<T>) {
            let _ = std::fs::remove_file(&path);
            let socket = UnixListener::bind(path).unwrap();
            serves.spawn(async move { match serve(socket, "test", live).await {} });
        }
        let (sights, sounds) = (sights(), sounds());
        begin(&mut serves, self.path("sights"), sights.clone());
        begin(&mut serves, self.path("sounds"), sounds.clone());
        Engine { sights, sounds, _serves: serves, size }
    }
}

impl Engine {
    pub fn waits_for_both(&self) {
        let is_there = || self.sights.receiver_count() == 1 && self.sounds.receiver_count() == 1;
        until("somebody takes it", is_there);
    }

    pub fn see(&self, slot: u64) {
        let (width, height) = self.size;
        let bright = (width * height) as usize;
        let pixels = [vec![grey(slot); bright], vec![128; bright / 2]].concat();
        let _ = self.sights.send(Arc::new(Seen { slot: slot as i64, width, height, pixels }));
    }

    pub fn hear(&self, slot: u64) {
        let (program, preview) = (vec![[level(slot), -level(slot)]; 1600], vec![[0.9; 2]; 1600]);
        let _ = self.sounds.send(Arc::new(Heard { slot: slot as i64, program, preview }));
    }

    /// Each slot at its time, for so many of them. Gives the first one.
    pub fn plays(&self, slots: u64) -> u64 {
        let first = now().next().0;
        for slot in first..first + slots {
            let left = grid().start_of(Slot(slot)).saturating_sub(ndi_now());
            std::thread::sleep(Duration::from_nanos(100 * left));
            self.hear(slot);
            self.see(slot);
        }
        first
    }
}

/// The slot that begins at this time.
pub fn slot_of(timecode_100ns: i64) -> u64 {
    let slot = grid().slot_of_stamp(timecode_100ns as u64);
    assert_eq!(grid().start_of(slot) as i64, timecode_100ns, "it is not the begin of a slot");
    slot.0
}

pub fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + LIMIT;
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
