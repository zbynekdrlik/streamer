use std::time::{Instant, SystemTime, UNIX_EPOCH};

use st_core::Now;

/// The time for the rules.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    began: Instant,
}

impl Clock {
    pub fn start() -> Self {
        Self { began: Instant::now() }
    }

    pub fn now(&self) -> Now {
        // A computer whose clock is before 1970 shows clients 0, and nothing else depends on it.
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let ms = |time: std::time::Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        Now { wall_ms: ms(wall), run_ms: ms(self.began.elapsed()) }
    }
}
