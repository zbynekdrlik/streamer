use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use st_core::{Now, Wanted};
use tracing::{error, info, warn};

/// How long a disk may take before it is told, in ms. One that is busy with a recording can need seconds.
const PATIENCE_MS: u64 = 5_000;
/// How soon a write that failed is tried again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long the end of the program waits for what is not on the disk yet: there is no broadcast for so long.
const LAST: Duration = Duration::from_secs(2);

/// What was on the disk at the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remembered {
    /// No file yet: streamer starts for the first time.
    Nothing,
    Wanted(Wanted),
    /// There is a file and it cannot be read. A damaged one is kept as `*.damaged`.
    Lost,
}

/// Keeps on the disk what is wanted, so that after a restart in the middle of a service all goes on. It writes on a
/// thread of its own, because a slow disk must not hold up the picture. Only the newest counts.
#[derive(Debug)]
pub struct Memory {
    /// None only at the end.
    to: Option<Sender<Job>>,
    /// Says nothing, only ends with the thread.
    ended: Receiver<()>,
    disk: Arc<OnDisk>,
    /// The newest that was given to the disk, and its number.
    newest: (u64, Option<Wanted>),
    /// Since when the disk has something to do, by the time that never goes back, and the number that was there then.
    waits: Option<(u64, u64)>,
}

#[derive(Debug)]
struct Job {
    number: u64,
    wanted: Wanted,
}

#[derive(Debug, Default)]
struct OnDisk {
    /// The number of what is there.
    number: AtomicU64,
    /// The last write failed.
    is_failing: AtomicBool,
}

impl Memory {
    /// Reads the file and starts to keep it.
    pub fn open(path: PathBuf) -> io::Result<(Self, Remembered)> {
        let remembered = read(&path);
        let (to, jobs) = channel();
        let (ends, ended) = channel();
        let disk = Arc::<OnDisk>::default();
        let there = Arc::clone(&disk);
        thread::Builder::new().name("memory".into()).spawn(move || {
            keep(&path, &jobs, &there);
            drop::<Sender<()>>(ends);
        })?;
        Ok((Self { to: Some(to), ended, disk, newest: (0, None), waits: None }, remembered))
    }

    /// Takes what is wanted now. The same again does not go to the disk.
    pub fn keep(&mut self, wanted: Wanted, now: Now) {
        if self.newest.1.as_ref() == Some(&wanted) {
            return;
        }
        let number = self.newest.0 + 1;
        self.newest = (number, Some(wanted.clone()));
        self.waits.get_or_insert((now.run_ms, self.disk.number.load(Ordering::Relaxed)));
        if let Some(to) = &self.to {
            // The thread ends only with this value.
            let _ = to.send(Job { number, wanted });
        }
    }

    /// Whether what is wanted does not get to the disk: a write failed, or it takes too long. To be asked again and
    /// again.
    pub fn is_behind(&mut self, now: Now) -> bool {
        let there = self.disk.number.load(Ordering::Relaxed);
        if there == self.newest.0 {
            self.waits = None;
        } else if self.waits.is_some_and(|(_, before)| before != there) {
            // A slow one that goes on is not stuck.
            self.waits = Some((now.run_ms, there));
        }
        let is_late = self.waits.is_some_and(|(since, _)| now.run_ms.saturating_sub(since) >= PATIENCE_MS);
        is_late || self.disk.is_failing.load(Ordering::Relaxed)
    }
}

/// What waits is still written, if the disk takes it.
impl Drop for Memory {
    fn drop(&mut self) {
        self.to = None;
        if let Err(RecvTimeoutError::Timeout) = self.ended.recv_timeout(LAST) {
            warn!("the disk does not answer, the last change may be lost");
        }
    }
}

fn read(path: &Path) -> Remembered {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            info!("nothing is remembered yet in {}", path.display());
            return Remembered::Nothing;
        }
        Err(e) => {
            error!("cannot read {}: {e}", path.display());
            return Remembered::Lost;
        }
    };
    match serde_json::from_slice(&text) {
        Ok(wanted) => Remembered::Wanted(wanted),
        Err(e) => {
            error!("{} is damaged: {e}", path.display());
            if let Err(e) = fs::rename(path, path.with_extension("damaged")) {
                error!("and it cannot be put aside: {e}");
            }
            Remembered::Lost
        }
    }
}

/// Writes a new file and puts it in place of the old one, so that a power cut leaves one of the two whole.
fn write(path: &Path, wanted: &Wanted) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(folder)?;
    let new = path.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(wanted)?)?;
    file.sync_all()?;
    fs::rename(&new, path)?;
    File::open(folder)?.sync_all()
}

fn keep(path: &Path, jobs: &Receiver<Job>, disk: &OnDisk) {
    while let Ok(mut job) = jobs.recv() {
        let mut is_end = false;
        loop {
            job = jobs.try_iter().last().unwrap_or(job);
            match write(path, &job.wanted) {
                Ok(()) => {
                    if disk.is_failing.swap(false, Ordering::Relaxed) {
                        info!("{} is written again", path.display());
                    }
                    disk.number.store(job.number, Ordering::Relaxed);
                    break;
                }
                Err(e) if is_end => return error!("the last change is lost: {e}"),
                Err(e) => {
                    if !disk.is_failing.swap(true, Ordering::Relaxed) {
                        error!("cannot write {}, it is tried again and again: {e}", path.display());
                    }
                }
            }
            match jobs.recv_timeout(AGAIN) {
                Ok(newer) => job = newer,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => is_end = true,
            }
        }
    }
}
