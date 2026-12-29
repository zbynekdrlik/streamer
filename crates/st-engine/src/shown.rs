use st_api::{SourceId, State};

/// Slots of the grid in a second.
const RATE: u64 = 30;

/// What goes out in one slot, as a source or as what that source has there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown<T> {
    pub first: T,
    pub fade: Option<Fade<T>>,
}

/// It goes over into another one. Of `all` slots that this takes, `passed` are over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fade<T> {
    pub to: T,
    pub passed: u64,
    pub all: u64,
}

impl<T> Shown<T> {
    pub fn only(first: T) -> Self {
        Self { first, fade: None }
    }

    pub fn map<U>(self, mut of: impl FnMut(T) -> U) -> Shown<U> {
        let first = of(self.first);
        let fade = self.fade.map(|Fade { to, passed, all }| Fade { to: of(to), passed, all });
        Shown { first, fade }
    }
}

/// Counts the slots of a fade. The rules know only its time, and picture and sound have to go by the same number.
#[derive(Debug, Default)]
pub(crate) struct Watcher {
    runs: Option<Running>,
}

#[derive(Debug)]
struct Running {
    /// Which one it is. No two begin in the same ms, because the second one is refused.
    began_ms: Option<u64>,
    passed: u64,
}

impl Watcher {
    /// What goes out in the next slot. To be asked once for each.
    pub fn next(&mut self, state: &State) -> Shown<SourceId> {
        let transition = &state.transition;
        let Some(from) = transition.from.filter(|_| transition.active) else {
            self.runs = None;
            return Shown::only(state.program);
        };
        let began_ms = transition.began_ms;
        let passed =
            self.runs.take().filter(|runs| runs.began_ms == began_ms).map_or(0, |runs| runs.passed + 1);
        self.runs = Some(Running { began_ms, passed });
        let all = (u64::from(transition.duration_ms) * RATE).div_ceil(1000);
        match passed < all {
            true => Shown { first: from, fade: Some(Fade { to: state.program, passed, all }) },
            false => Shown::only(state.program),
        }
    }
}
