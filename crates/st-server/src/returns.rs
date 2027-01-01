//! The output as it comes back, from the program that plays it again: how it goes, and what there is to hear.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use st_api::{BackFrom, OutputBack};
use st_beside::back::{Back, Backs, Comes, backs};
use st_beside::hear;
use tokio::net::UnixStream;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tracing::{info, warn};

/// It says something thirty times a second. After this it is not there.
const SILENT: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(1);
/// It begins anew in a second or two, and a broadcast takes as long until it comes back.
const GONE: Duration = Duration::from_secs(5);
/// Samples in a millisecond.
const MS: u64 = 48;

/// The newest of what `streamer-final` says. A copy is the same one.
#[derive(Clone)]
pub struct Returns(Arc<Inner>);

struct Inner {
    /// For whoever plays it. An empty one is there, too, when the program is gone.
    backs: Backs,
    now: watch::Sender<Known>,
}

struct Known {
    /// None since then.
    said: Result<OutputBack, Instant>,
    /// Since when nothing of the output comes, while the program says so.
    nothing: Option<Instant>,
}

impl Returns {
    /// Of a program that says it at `socket`. It need not be there yet. Has to be called inside of tokio.
    pub fn to(socket: PathBuf) -> Self {
        let returns = Self::new();
        let to = returns.clone();
        tokio::spawn(async move { to.follow(&socket).await });
        returns
    }

    /// Of somebody in this program. Has to be called inside of tokio.
    pub fn here(from: &Backs) -> Self {
        let returns = Self::new();
        let (to, mut from) = (returns.clone(), from.subscribe());
        tokio::spawn(async move {
            loop {
                match from.recv().await {
                    Ok(back) => to.take(back),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
        returns
    }

    fn new() -> Self {
        let now = watch::channel(Known { said: Err(Instant::now()), nothing: None }).0;
        Self(Arc::new(Inner { backs: backs(), now }))
    }

    /// Everything from now on.
    pub(crate) fn play(&self) -> Receiver<Arc<Back>> {
        self.0.backs.subscribe()
    }

    /// None while the program says nothing.
    pub(crate) fn now(&self) -> Option<OutputBack> {
        self.0.now.borrow().said.as_ref().ok().copied()
    }

    /// What is wrong with it for longer than a start takes, in Slovak. `is_expected` says whether the output has to come.
    pub(crate) fn trouble(&self, is_expected: bool) -> Option<&'static str> {
        let known = self.0.now.borrow();
        match (&known.said, known.nothing) {
            (Err(since), _) if since.elapsed() >= GONE => Some("Kontrola výstupu neodpovedá"),
            (Ok(_), Some(since)) if is_expected && since.elapsed() >= GONE => {
                Some("Výstup sa nevracia, na stránke ho nevidno")
            }
            _ => None,
        }
    }

    fn take(&self, back: Arc<Back>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        self.0.now.send_modify(|known| known.take(&back, now.as_millis() as u64));
        // Nobody need play it.
        let _ = self.0.backs.send(back);
    }

    async fn follow(&self, socket: &Path) {
        loop {
            if let Ok(mut from) = UnixStream::connect(socket).await {
                while let Ok(Ok(Some(back))) = timeout(SILENT, hear::<Back>(&mut from)).await {
                    if self.0.now.borrow().said.is_err() {
                        info!("streamer-final is there");
                    }
                    self.take(Arc::new(back));
                }
                // One that is stuck takes a connection and says nothing. Then it is silent since the first time.
                if self.0.now.borrow().said.is_ok() {
                    warn!("streamer-final says nothing any more");
                    self.0.now.send_replace(Known { said: Err(Instant::now()), nothing: None });
                    let _ = self.0.backs.send(Arc::default());
                }
            }
            sleep(AGAIN).await;
        }
    }
}

impl Known {
    fn take(&mut self, back: &Back, now_ms: u64) {
        let counts = back.counts;
        let from = match back.comes {
            Comes::No => None,
            Comes::FromEngine => Some(BackFrom::Engine),
            Comes::FromRestreamer => Some(BackFrom::Restreamer),
        };
        self.nothing = from.is_none().then(|| self.nothing.unwrap_or_else(Instant::now));
        let mut now = OutputBack {
            since_ms: back.since_ms,
            from,
            pictures: counts.pictures,
            missing: counts.missing,
            late: counts.late,
            damaged: counts.damaged,
            silent_ms: counts.silent / MS,
            fault_at_ms: None,
        };
        // The same program as before. Another one began at 0 again.
        let before = self.said.as_ref().ok().filter(|before| before.since_ms == now.since_ms);
        let is_new = now.faults() > before.map_or(0, OutputBack::faults);
        now.fault_at_ms = if is_new { Some(now_ms) } else { before.and_then(|it| it.fault_at_ms) };
        self.said = Ok(now);
    }
}

#[cfg(test)]
mod tests {
    use st_beside::back::Counts;

    use super::*;

    fn back(since_ms: u64, comes: Comes, counts: Counts) -> Back {
        Back { since_ms, comes, counts, sound: vec![] }
    }

    #[test]
    fn the_last_fault_has_its_time() {
        let mut known = Known { said: Err(Instant::now()), nothing: None };
        let mut take = |since_ms, counts, now_ms| {
            known.take(&back(since_ms, Comes::FromRestreamer, counts), now_ms);
            let now = known.said.unwrap();
            (now.faults(), now.fault_at_ms)
        };
        let well = Counts { pictures: 7, ..Counts::default() };
        assert_eq!(take(1, well, 10), (0, None));
        assert_eq!(take(1, Counts { missing: 1, ..well }, 20), (1, Some(20)));
        assert_eq!(take(1, Counts { missing: 1, pictures: 8, ..well }, 30), (1, Some(20)));
        assert_eq!(take(1, Counts { missing: 1, late: 1, ..well }, 40), (2, Some(40)));
        assert_eq!(take(1, Counts { missing: 1, late: 1, damaged: 1, ..well }, 50), (3, Some(50)));
        let all = Counts { missing: 1, late: 1, damaged: 1, silent: 96, ..well };
        assert_eq!(take(1, all, 60), (5, Some(60)));
        // Another program.
        assert_eq!(take(2, well, 70), (0, None));
        // Whoever comes later sees that there was one, and not when.
        assert_eq!(take(3, all, 80), (5, Some(80)));
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_wrong_for_long_is_told() {
        let returns = Returns::new();
        let after = async |seconds| {
            sleep(Duration::from_secs(seconds)).await;
            (returns.trouble(true), returns.trouble(false))
        };
        let says = |comes| returns.take(Arc::new(back(1, comes, Counts::default())));
        assert_eq!(after(4).await, (None, None), "it may be late");
        let gone = Some("Kontrola výstupu neodpovedá");
        assert_eq!(after(1).await, (gone, gone));
        says(Comes::FromEngine);
        assert_eq!(after(9).await, (None, None));
        says(Comes::No);
        assert_eq!(after(4).await, (None, None), "the broadcast only begins");
        says(Comes::No);
        assert_eq!(after(1).await, (Some("Výstup sa nevracia, na stránke ho nevidno"), None));
        says(Comes::FromRestreamer);
        assert_eq!(after(0).await, (None, None));
    }
}
