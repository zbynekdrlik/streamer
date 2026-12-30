use std::time::{Duration, Instant};

use sd_notify::NotifyState;
use tracing::warn;

/// Tells systemd that the program lives, which ends it else. Nobody hears this when somebody else started it.
pub struct Life {
    told: Instant,
    is_deaf: bool,
}

impl Life {
    /// The program is ready.
    pub fn begins() -> Self {
        let mut it = Self { told: Instant::now(), is_deaf: false };
        it.tell(NotifyState::Ready);
        it
    }

    /// Once a second is enough. Each word waits when systemd does not read them.
    pub fn goes_on(&mut self) {
        if self.told.elapsed() >= Duration::from_secs(1) {
            self.tell(NotifyState::Watchdog);
        }
    }

    fn tell(&mut self, word: NotifyState) {
        self.told = Instant::now();
        if let Err(e) = sd_notify::notify(&[word])
            && !std::mem::replace(&mut self.is_deaf, true)
        {
            warn!("systemd does not hear whether the program lives: {e}");
        }
    }
}
