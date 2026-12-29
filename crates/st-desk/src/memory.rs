use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use st_core::Now;
use tracing::{error, info, warn};

/// How long a disk may take before it is told, in ms. One that is busy with a recording can need seconds.
const PATIENCE_MS: u64 = 5_000;
/// How soon a write that failed is tried again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long the end of the program waits for what is not on the disk yet, for each file: there is no broadcast for so
/// long.
const LAST: Duration = Duration::from_secs(2);

/// What was on the disk at the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remembered<T> {
    /// No file yet.
    Nothing,
    Kept(T),
    /// There is a file and it cannot be read. It is kept as `*.damaged`.
    Lost,
}

/// Keeps a value on the disk over a restart, such as what is wanted: then in the middle of a service all goes on. It
/// writes on a thread of its own, because a slow disk must not hold up the picture. Only the newest counts.
#[derive(Debug)]
pub struct Memory<T> {
    /// None only at the end.
    to: Option<Sender<Job<T>>>,
    /// Says nothing, only ends with the thread.
    ended: Receiver<()>,
    disk: Arc<OnDisk>,
    /// The newest that was given to the disk, and its number.
    newest: (u64, Option<T>),
    /// Since when the disk has something to do, by the time that never goes back, and the number that was there then.
    waits: Option<(u64, u64)>,
}

#[derive(Debug)]
struct Job<T> {
    number: u64,
    value: T,
}

#[derive(Debug, Default)]
struct OnDisk {
    /// The number of what is there.
    number: AtomicU64,
    /// The last write failed.
    is_failing: AtomicBool,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned + Send + 'static> Memory<T> {
    /// Reads the file and starts to keep it.
    pub fn open(path: PathBuf) -> io::Result<(Self, Remembered<T>)> {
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

    /// Takes the newest value. The same again does not go to the disk.
    pub fn keep(&mut self, value: T, now: Now) {
        if self.newest.1.as_ref() == Some(&value) {
            return;
        }
        let number = self.newest.0 + 1;
        self.newest = (number, Some(value.clone()));
        self.waits.get_or_insert((now.run_ms, self.disk.number.load(Ordering::Relaxed)));
        if let Some(to) = &self.to {
            // The thread ends only with this value.
            let _ = to.send(Job { number, value });
        }
    }

    /// Whether the newest does not get to the disk: a write failed, or it takes too long. To be asked again and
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
impl<T> Drop for Memory<T> {
    fn drop(&mut self) {
        self.to = None;
        if let Err(RecvTimeoutError::Timeout) = self.ended.recv_timeout(LAST) {
            warn!("the disk does not answer, the last change may be lost");
        }
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Remembered<T> {
    let value = match fs::read(path) {
        Ok(text) => serde_json::from_slice(&text).map_err(io::Error::from),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            info!("nothing is kept yet in {}", path.display());
            return Remembered::Nothing;
        }
        Err(e) => Err(e),
    };
    match value {
        Ok(value) => Remembered::Kept(value),
        Err(e) => {
            error!("cannot read {}: {e}", path.display());
            if let Err(e) = put_aside(path) {
                error!("and it cannot be put aside: {e}");
            }
            Remembered::Lost
        }
    }
}

/// Gives the file a second name. It keeps the first one until another takes its place: a start that ends before that
/// must not look like the very first one. What the system gives no second name, such as a file of another user, goes
/// away under the new one.
fn put_aside(path: &Path) -> io::Result<()> {
    let aside = path.with_extension("damaged");
    // Mostly there is none. One that does not go away stops the next line, and that is told.
    let _ = fs::remove_file(&aside);
    fs::hard_link(path, &aside).or_else(|_| fs::rename(path, &aside))
}

/// Writes a new file and puts it in place of the old one, so that a power cut leaves one of the two whole.
fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    fs::create_dir_all(folder)?;
    let new = path.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    fs::rename(&new, path)?;
    File::open(folder)?.sync_all()
}

fn keep<T: Serialize>(path: &Path, jobs: &Receiver<Job<T>>, disk: &OnDisk) {
    while let Ok(mut job) = jobs.recv() {
        let mut is_end = false;
        loop {
            job = jobs.try_iter().last().unwrap_or(job);
            match write(path, &job.value) {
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

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Instant;

    use st_core::{Wanted, WantedBroadcast};

    use super::*;

    /// Nobody asked how it goes between the first one, which got there, and the second.
    #[test]
    fn a_slow_disk_that_goes_on_is_not_stuck() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("wanted.json");
        let wanted =
            |run| Wanted { broadcast: WantedBroadcast { run, ..Default::default() }, ..Wanted::default() };
        let at = |run_ms| Now { wall_ms: 0, run_ms };
        let (mut memory, _) = Memory::open(path.clone()).unwrap();
        memory.keep(wanted(1), at(0));
        let began = Instant::now();
        while memory.disk.number.load(Ordering::Relaxed) != 1 {
            assert!(began.elapsed() < Duration::from_secs(10), "it is not written");
            thread::sleep(Duration::from_millis(1));
        }
        // Opening the pipe waits until somebody reads it.
        let pipe = path.with_extension("new");
        assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        memory.keep(wanted(2), at(4_000));
        assert!(!memory.is_behind(at(5_000)), "the second waits for one second");
        assert!(!memory.is_behind(at(9_999)));
        assert!(memory.is_behind(at(10_000)));
    }
}
