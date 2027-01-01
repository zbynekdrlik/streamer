//! The thread that decodes the picture and has it seen.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use st_send::Picture;
use tracing::{error, warn};

use crate::diary::Last;

/// How often it is asked whether somebody looks.
const TURN: Duration = Duration::from_millis(100);

/// So many slots may wait for the decoder. Whoever begins to look has it decode up to two seconds at once, which takes it
/// a few slots. What waits longer than this is given up, and it begins anew with a key picture.
pub const WAITING: usize = 45;

/// Whatever decodes a picture on the card, and has others see it.
pub trait Film {
    /// Decodes the next one. When it is `due` at some time, in ns since 1970, it is seen, and else only the next one needs
    /// it. Says what is wrong with it. An error is the end of the film.
    fn decode(&mut self, data: &[u8], due: Option<i64>) -> anyhow::Result<Option<String>>;

    /// How many look at it.
    fn lookers(&self) -> usize;
}

enum Job {
    Show { pictures: Vec<Arc<Picture>>, fresh: usize, due: i64 },
    Ends,
}

/// What the thread says.
struct Told {
    /// Somebody looks. Nobody knows it before there is a film, and then the first picture makes one.
    looks: AtomicBool,
    waits: AtomicUsize,
    damaged: AtomicU64,
    /// Since when it does what it does now.
    busy: Mutex<Option<Instant>>,
    /// It ended, and why.
    failed: AtomicBool,
}

impl Told {
    fn busy(&self) -> MutexGuard<'_, Option<Instant>> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Has the picture seen by whoever looks. Nobody waits for it.
pub struct Screen {
    jobs: Sender<Job>,
    told: Arc<Told>,
    is_shown: bool,
}

impl Screen {
    /// `open` begins a film. It is asked for one when there is a picture, and for the next one after the output was gone.
    pub fn start<F: Film>(open: impl FnMut() -> anyhow::Result<F> + Send + 'static) -> io::Result<Self> {
        let (jobs, todo) = channel();
        let told = Arc::new(Told {
            looks: AtomicBool::new(true),
            waits: AtomicUsize::new(0),
            damaged: AtomicU64::new(0),
            busy: Mutex::new(None),
            failed: AtomicBool::new(false),
        });
        let thread = thread::Builder::new().name("decoder".into());
        thread.spawn({
            let told = Arc::clone(&told);
            move || {
                if let Err(e) = work(open, &todo, &told) {
                    error!("the output is not decoded any more: {e:#}");
                }
                // Also the usual end, which nobody hears.
                told.failed.store(true, Ordering::Release);
            }
        })?;
        Ok(Self { jobs, told, is_shown: false })
    }

    /// Whether somebody looks, and the decoder has time.
    pub fn looks(&self) -> bool {
        self.told.looks.load(Ordering::Acquire) && self.told.waits.load(Ordering::Acquire) < WAITING
    }

    /// Of these only the last one is seen, at its time in ns since 1970. Only so many of them, the last ones, are `fresh`:
    /// what is wrong with the others was counted in their time, or nobody looked.
    pub fn show(&mut self, pictures: Vec<Arc<Picture>>, fresh: usize, due: i64) {
        if !pictures.is_empty() {
            self.is_shown = true;
            self.give(Job::Show { pictures, fresh, due });
        }
    }

    /// Nothing comes any more, and nobody may take the last picture for what goes out.
    pub fn ends(&mut self) {
        if std::mem::take(&mut self.is_shown) {
            self.give(Job::Ends);
        }
    }

    fn give(&self, job: Job) {
        self.told.waits.fetch_add(1, Ordering::AcqRel);
        // When nobody takes it, `is_well` says so.
        let _ = self.jobs.send(job);
    }

    /// So many pictures were not whole since the last time.
    pub fn damaged(&self) -> u64 {
        self.told.damaged.swap(0, Ordering::AcqRel)
    }

    /// Not when the film failed, or does one thing for longer than this: then the driver of the card hangs, and only the
    /// end of the program helps.
    pub fn is_well(&self, patience: Duration) -> bool {
        let hangs = self.told.busy().is_some_and(|since| patience.checked_sub(since.elapsed()).is_none());
        !hangs && !self.told.failed.load(Ordering::Acquire)
    }
}

/// Until nobody gives it anything any more.
fn work<F: Film>(
    mut open: impl FnMut() -> anyhow::Result<F>,
    todo: &Receiver<Job>,
    told: &Told,
) -> anyhow::Result<()> {
    let mut film = None;
    // What is wrong with the picture now. Each fault stands in the log once.
    let mut wrong = Last::default();
    loop {
        match todo.recv_timeout(TURN) {
            Ok(job) => {
                match job {
                    Job::Show { pictures, fresh, due } => {
                        *told.busy() = Some(Instant::now());
                        let film = match &mut film {
                            Some(film) => film,
                            none => none.insert(open()?),
                        };
                        for (n, picture) in pictures.iter().enumerate() {
                            let left = pictures.len() - n;
                            let now = film.decode(&picture.data, (left == 1).then_some(due))?;
                            let counts = now.is_some() && left <= fresh;
                            told.damaged.fetch_add(u64::from(counts), Ordering::AcqRel);
                            let words = match &now {
                                Some(what) => format!("the picture is damaged: {what}"),
                                None => "the picture is whole again".into(),
                            };
                            if wrong.is_new(now) {
                                warn!("{words}");
                            }
                            *told.busy() = Some(Instant::now());
                        }
                    }
                    Job::Ends => film = None,
                }
                *told.busy() = None;
                told.waits.fetch_sub(1, Ordering::AcqRel);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        told.looks.store(film.as_ref().is_none_or(|film| film.lookers() > 0), Ordering::Release);
    }
}
