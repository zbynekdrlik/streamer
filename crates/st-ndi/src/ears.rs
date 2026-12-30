use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ndi_output::{Grid, RATE, Slot, Sound};
use st_beside::sound::Heard;

use crate::{Broadcast, Task, follow};

/// So long after its slot began the sound may still come. Then it is silent. After a stall of 0.2 s the engine first makes
/// the pictures that it missed.
const WAITS: Duration = Duration::from_millis(400);
/// So much is kept for a network that is held up: three seconds.
const KEEPS: usize = 90;

/// The sound of the engine, for as long as this is there.
pub struct Ears {
    grid: Grid,
    kept: Arc<Kept>,
    _task: Task,
}

#[derive(Default)]
struct Kept {
    /// One slot after the other. Some can be missing.
    slots: Mutex<VecDeque<(u64, Vec<[f32; 2]>)>>,
    comes: Condvar,
}

/// What there is of a slot.
#[derive(Debug, PartialEq)]
enum Found {
    Sound(Vec<[f32; 2]>),
    /// It can still come.
    Waits,
    /// A later one is there.
    Missing,
}

impl Ears {
    pub fn open(from: &Broadcast) -> Self {
        let kept = Arc::<Kept>::default();
        let (socket, to) = (from.sounds.clone(), Arc::clone(&kept));
        let listen = async move { follow(&socket, "sound", |heard| to.keep(heard)).await };
        Self { grid: from.grid, kept, _task: Task(from.runtime.spawn(listen)) }
    }
}

impl Sound for Ears {
    fn due_ns(&self, slot: Slot) -> i64 {
        // It comes within its slot, and whoever asks for it is given it as soon as it is there.
        self.grid.start_ns(slot)
    }

    fn of(&mut self, slot: Slot) -> anyhow::Result<Vec<[f32; 2]>> {
        let until = self.due_ns(slot) + WAITS.as_nanos() as i64;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as i64;
        // After the clock was set back it can be far away.
        let left = Duration::from_nanos((until - now).max(0) as u64).min(WAITS);
        let silence = || vec![[0.0; 2]; RATE as usize / self.grid.rate() as usize];
        Ok(self.kept.wait_for(slot.0, left).unwrap_or_else(silence))
    }
}

impl Kept {
    fn slots(&self) -> MutexGuard<'_, VecDeque<(u64, Vec<[f32; 2]>)>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, heard: Heard) {
        let slot = heard.slot as u64;
        let mut slots = self.slots();
        // The clock was set back.
        if slots.back().is_some_and(|(last, _)| *last >= slot) {
            slots.clear();
        }
        if slots.len() == KEEPS {
            slots.pop_front();
        }
        slots.push_back((slot, heard.program));
        self.comes.notify_all();
    }

    fn wait_for(&self, slot: u64, left: Duration) -> Option<Vec<[f32; 2]>> {
        let waits = |slots: &mut VecDeque<_>| find(slots, slot) == Found::Waits;
        let slots = self.comes.wait_timeout_while(self.slots(), left, waits);
        match find(&slots.unwrap_or_else(PoisonError::into_inner).0, slot) {
            Found::Sound(frames) => Some(frames),
            Found::Waits | Found::Missing => None,
        }
    }
}

fn find(slots: &VecDeque<(u64, Vec<[f32; 2]>)>, slot: u64) -> Found {
    match slots.iter().find(|(its, _)| *its >= slot) {
        Some((its, frames)) if *its == slot => Found::Sound(frames.clone()),
        Some(_) => Found::Missing,
        None => Found::Waits,
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn heard(slot: i64) -> Heard {
        Heard { slot, program: vec![[slot as f32; 2]], preview: vec![[0.0; 2]] }
    }

    #[test]
    fn what_was_not_heard_is_not_waited_for_when_a_later_one_is_there() {
        let kept = Kept::default();
        [7, 8, 10].into_iter().for_each(|slot| kept.keep(heard(slot)));
        for (slot, there) in [(6, false), (7, true), (8, true), (9, false), (10, true)] {
            let sound = there.then(|| vec![[slot as f32; 2]]);
            assert_eq!(kept.wait_for(slot, LONG), sound, "{slot}");
        }
    }

    #[test]
    fn what_can_still_come_is_waited_for() {
        let kept = Arc::<Kept>::default();
        let short = Duration::from_millis(30);
        let began = Instant::now();
        assert_eq!(kept.wait_for(1, short), None);
        assert!(began.elapsed() >= short);
        let waits = thread::spawn({
            let kept = Arc::clone(&kept);
            move || kept.wait_for(2, LONG)
        });
        kept.keep(heard(1));
        thread::sleep(short);
        assert!(!waits.is_finished());
        kept.keep(heard(2));
        assert_eq!(waits.join().unwrap(), Some(vec![[2.0; 2]]));
    }

    #[test]
    fn three_seconds_are_kept_and_nothing_from_a_clock_that_was_set() {
        let kept = Kept::default();
        (1..=91).for_each(|slot| kept.keep(heard(slot)));
        assert_eq!((kept.wait_for(1, LONG), kept.wait_for(2, LONG)), (None, Some(vec![[2.0; 2]])));
        kept.keep(heard(50));
        kept.keep(heard(51));
        let there = [49, 50, 51].map(|slot| kept.wait_for(slot, LONG).is_some());
        assert_eq!(there, [false, true, true]);
        assert_eq!(kept.wait_for(52, Duration::ZERO), None);
        kept.keep(heard(51));
        assert_eq!(kept.slots().len(), 1, "the same one again");
    }
}
