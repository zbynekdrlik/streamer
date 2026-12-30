use st_api::{SourceId, State};

/// Slots of the grid in a second.
pub(crate) const RATE: u64 = 30;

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
    /// Which one it is. When another one begins in the same ms, nothing of the first one has been seen yet.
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

#[cfg(test)]
mod tests {
    use st_api::{Settings, Transition, TransitionKind};
    use st_core::{Now, Setup};
    use st_desk::Desk;

    use super::*;

    /// Between two pictures the rules can end a fade a little later than its last slot, because they go by the time.
    #[test]
    fn a_fade_has_as_many_slots_as_its_length() {
        let setup = Setup {
            version: "1".into(),
            box_name: "box".into(),
            settings: Settings { fade_ms: 0, ..Settings::default() },
            people: Vec::new(),
        };
        let mut state = Desk::open(setup, None, Now { wall_ms: 0, run_ms: 0 }).unwrap().state().clone();
        state.program = SourceId::Post;
        let from = Some(SourceId::Pre);
        state.transition = Transition {
            active: true,
            kind: TransitionKind::Fade,
            duration_ms: 100,
            from,
            began_ms: Some(7),
        };
        let mut watcher = Watcher::default();
        let fade = |passed| Some(Fade { to: SourceId::Post, passed, all: 3 });
        for passed in 0..3 {
            assert_eq!(watcher.next(&state), Shown { first: SourceId::Pre, fade: fade(passed) });
        }
        assert_eq!(watcher.next(&state), Shown::only(SourceId::Post));

        // Another one begins at once, and then it is over.
        state.transition.began_ms = Some(107);
        assert_eq!(watcher.next(&state), Shown { first: SourceId::Pre, fade: fade(0) });
        state.transition.active = false;
        assert_eq!(watcher.next(&state), Shown::only(SourceId::Post));
        state.transition.active = true;
        assert_eq!(watcher.next(&state), Shown { first: SourceId::Pre, fade: fade(0) });
    }
}
