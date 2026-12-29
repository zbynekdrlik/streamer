//! What goes out and what goes out next.

use st_api::{MAX_FADE_MS, SourceId, Transition, TransitionKind};

use crate::{Now, Refused};

#[derive(Clone, Debug)]
pub(crate) struct Switch {
    pub program: SourceId,
    /// Never the same as `program`.
    pub preview: SourceId,
    /// The one that runs or the last one.
    pub transition: Transition,
    /// When the fade that runs ends, in the time that never goes back.
    ends_at_run_ms: Option<u64>,
}

impl Switch {
    pub fn new(program: SourceId, preview: SourceId) -> Self {
        Self {
            program,
            preview,
            transition: Transition {
                active: false,
                kind: TransitionKind::Cut,
                duration_ms: 0,
                from: None,
                began_ms: None,
            },
            ends_at_run_ms: None,
        }
    }

    pub fn is_fading(&self) -> bool {
        self.transition.active
    }

    pub fn show_next(&mut self, source: SourceId) {
        if source != self.program {
            self.preview = source;
        }
    }

    /// Puts `source` on the air. `fade_ms` is none for a cut.
    pub fn change_to(&mut self, source: SourceId, fade_ms: Option<u32>, now: Now) {
        self.end_fade();
        if source == self.program {
            return;
        }
        let from = std::mem::replace(&mut self.program, source);
        self.preview = from;
        // A fade of no length is a cut.
        let fade_ms = fade_ms.filter(|&ms| ms != 0);
        self.transition = Transition {
            active: fade_ms.is_some(),
            kind: if fade_ms.is_some() { TransitionKind::Fade } else { TransitionKind::Cut },
            duration_ms: fade_ms.unwrap_or(0),
            from: fade_ms.and(Some(from)),
            began_ms: fade_ms.and(Some(now.wall_ms)),
        };
        self.ends_at_run_ms = fade_ms.map(|ms| now.run_ms + u64::from(ms));
    }

    pub fn end_fade(&mut self) {
        self.transition.active = false;
        self.transition.from = None;
        self.transition.began_ms = None;
        self.ends_at_run_ms = None;
    }

    pub fn step(&mut self, now: Now) {
        if self.ends_at_run_ms.is_some_and(|end| now.run_ms >= end) {
            self.end_fade();
        }
    }
}

/// How long the wanted change takes: none for a cut.
pub(crate) fn length(kind: TransitionKind, wanted: Option<u32>, usual: u32) -> Result<Option<u32>, Refused> {
    match kind {
        TransitionKind::Cut => Ok(None),
        TransitionKind::Fade => match wanted.unwrap_or(usual) {
            ms if ms > MAX_FADE_MS => Err(Refused::TooLong(ms)),
            ms => Ok(Some(ms)),
        },
        TransitionKind::Unknown => Err(Refused::UnknownKind),
    }
}
