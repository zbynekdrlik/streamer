/// The engine makes up for one stall in steps, so what it leaves out in this time is one trouble.
const STALL_MS: u64 = 1000;
/// After so long a stall is no news any more.
const FORGIVEN_MS: u64 = 60_000;

/// When the engine had no time for its pictures. Once is over before anybody could do anything. Again and again is not.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Gaps {
    last_ms: Option<u64>,
    /// Until then it is said.
    until_ms: u64,
}

impl Gaps {
    /// `now_ms` never goes back.
    pub fn sees(&mut self, now_ms: u64) {
        let since = self.last_ms.map(|last| now_ms.saturating_sub(last));
        if since.is_some_and(|since| since < STALL_MS) {
            return;
        }
        if since.is_some_and(|since| since < FORGIVEN_MS) {
            self.until_ms = now_ms.saturating_add(FORGIVEN_MS);
        }
        self.last_ms = Some(now_ms);
    }

    pub fn are_many(self, now_ms: u64) -> bool {
        now_ms < self.until_ms
    }
}
