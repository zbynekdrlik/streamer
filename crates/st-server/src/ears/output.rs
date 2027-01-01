//! What goes out, to hear and as a level, from the output as it comes back.

use std::sync::{Arc, Mutex, PoisonError};

use st_api::Level;
use st_beside::back::{Back, Comes};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;

use super::meter::Meter;
use super::{Inner, Voice};

/// How loud it was since somebody looked. The levels go by the engine, which is not in step with what comes back.
#[derive(Default)]
pub(super) struct Loudest(Mutex<(Option<Level>, bool)>);

impl Loudest {
    fn hear(&self, level: Option<Level>) {
        let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *now = match (level, *now) {
            (Some(new), (Some(old), false)) => {
                let [left, right] = [0, 1].map(|side| new.peak_db[side].max(old.peak_db[side]));
                (Some(Level { peak_db: [left, right], ..new }), false)
            }
            (new, _) => (new, false),
        };
    }

    /// None while nothing of it comes. Until the next piece comes it is the same one.
    pub(super) fn look(&self) -> Option<Level> {
        let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        now.1 = true;
        now.0
    }
}

/// As long as something can come.
pub(super) async fn play(mut backs: Receiver<Arc<Back>>, inner: Arc<Inner>) {
    let (mut meter, mut voice) = (None, None);
    loop {
        let back = match backs.recv().await {
            Ok(back) => back,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        let comes = back.comes != Comes::No;
        inner.program.is_there.send_replace(comes);
        if !comes {
            meter = None;
            inner.loudest.hear(None);
            continue;
        }
        if inner.levels.receiver_count() != 0 {
            let meter: &mut Meter = meter.get_or_insert_default();
            inner.loudest.hear(Some(meter.hear(&back.sound)));
        } else {
            meter = None;
            inner.loudest.hear(None);
        }
        if inner.program.packets.receiver_count() != 0 {
            inner.program.say(voice.get_or_insert_default(), back.at_ns, &back.sound);
        } else {
            voice = None::<Voice>;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_peak_is_lost_between_two_looks() {
        let level = |left, right| Some(Level { peak_db: [left, right], lufs: Some(left) });
        let loudest = Loudest::default();
        assert_eq!(loudest.look(), None);
        loudest.hear(level(-10.0, -20.0));
        loudest.hear(level(-15.0, -12.0));
        let both = Some(Level { peak_db: [-10.0, -12.0], lufs: Some(-15.0) });
        assert_eq!((loudest.look(), loudest.look()), (both, both), "nothing new has come");
        loudest.hear(level(-30.0, -30.0));
        assert_eq!(loudest.look(), level(-30.0, -30.0));
        loudest.hear(None);
        assert_eq!(loudest.look(), None);
    }
}
