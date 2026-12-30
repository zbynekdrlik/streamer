use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ndi_output::{Grid, PictureForm, Pictures, SentPicture, Slot};
use st_beside::sight::Seen;

use crate::{Broadcast, Task, follow};

/// So many pictures wait. When the network takes too long, the oldest one is left out for the next.
const WAIT: usize = 2;

/// The pictures of the engine, for as long as this is there.
pub struct Eyes {
    grid: Grid,
    kept: Arc<Kept>,
    /// The last one.
    seen: Option<Seen>,
    _task: Task,
}

#[derive(Default)]
struct Kept {
    pictures: Mutex<VecDeque<Seen>>,
    comes: Condvar,
}

impl Eyes {
    pub fn open(from: &Broadcast) -> Self {
        let (socket, to) = (from.sights.clone(), Arc::<Kept>::default());
        let kept = Arc::clone(&to);
        let look = async move { follow(&socket, "picture", |seen| to.keep(seen)).await };
        Self { grid: from.grid, kept, seen: None, _task: Task(from.runtime.spawn(look)) }
    }
}

impl Kept {
    fn pictures(&self) -> MutexGuard<'_, VecDeque<Seen>> {
        self.pictures.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, seen: Seen) {
        let mut pictures = self.pictures();
        if pictures.len() == WAIT {
            pictures.pop_front();
        }
        pictures.push_back(seen);
        self.comes.notify_all();
    }

    fn next(&self, within: Duration) -> Option<Seen> {
        let waits = |pictures: &mut VecDeque<_>| pictures.is_empty();
        let pictures = self.comes.wait_timeout_while(self.pictures(), within, waits);
        pictures.unwrap_or_else(PoisonError::into_inner).0.pop_front()
    }
}

impl Pictures for Eyes {
    fn next(&mut self, within: Duration) -> anyhow::Result<Option<SentPicture<'_>>> {
        let Some(seen) = self.kept.next(within) else { return Ok(None) };
        let seen = self.seen.insert(seen);
        Ok(Some(SentPicture {
            form: PictureForm::Nv12,
            width: seen.width,
            height: seen.height,
            pixels: &seen.pixels,
            timecode_100ns: self.grid.start_of(Slot(seen.slot.try_into()?)) as i64,
        }))
    }
}
