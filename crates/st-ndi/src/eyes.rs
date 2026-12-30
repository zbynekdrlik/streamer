use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use anyhow::bail;
use ndi_output::{Grid, PictureForm, Pictures, SentPicture, Slot};
use st_beside::sight::Seen;

use crate::{Broadcast, Task, follow};

/// So many pictures wait. One more is left out: the network takes too long then.
const WAIT: usize = 2;

/// The pictures of the engine, for as long as this is there.
pub struct Eyes {
    grid: Grid,
    comes: Receiver<Seen>,
    /// The last one.
    seen: Option<Seen>,
    _task: Task,
}

impl Eyes {
    pub fn open(from: &Broadcast) -> Self {
        let (to, comes) = sync_channel(WAIT);
        let socket = from.sights.clone();
        let look = async move { follow(&socket, "picture", |seen| drop(to.try_send(seen))).await };
        Self { grid: from.grid, comes, seen: None, _task: Task(from.runtime.spawn(look)) }
    }
}

impl Pictures for Eyes {
    fn next(&mut self, within: Duration) -> anyhow::Result<Option<SentPicture<'_>>> {
        let seen = match self.comes.recv_timeout(within) {
            Ok(seen) => self.seen.insert(seen),
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("nobody looks any more"),
        };
        Ok(Some(SentPicture {
            form: PictureForm::Nv12,
            width: seen.width,
            height: seen.height,
            pixels: &seen.pixels,
            timecode_100ns: self.grid.start_of(Slot(seen.slot.try_into()?)) as i64,
        }))
    }
}
