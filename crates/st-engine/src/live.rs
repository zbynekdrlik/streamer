use grid_source::Slot;
use st_api::{Inputs, Signal, SourceId};
use st_sound::{Frame, PICTURE};

use crate::dante::Dante;
use crate::engine::Sources;
use crate::strih::Strih;

/// What a stream computer has on the rig. The program of the strih is PRO, and for tools TEST. PRE and POST are black
/// and silent until their pages come (#5).
pub struct Live<P> {
    strih: Strih<P>,
    dante: Dante,
    since_ms: u64,
    /// What the strih had for the slot that was asked for last. It counts each question.
    last: Option<(Slot, Option<P>)>,
}

impl<P: Clone + Send + 'static> Live<P> {
    /// `since_ms` is when both began, for the counts.
    pub fn new(strih: Strih<P>, dante: Dante, since_ms: u64) -> Self {
        Self { strih, dante, since_ms, last: None }
    }
}

fn is_the_strih(source: SourceId) -> bool {
    matches!(source, SourceId::Pro | SourceId::Test)
}

impl<P: Clone + Send + 'static> Sources for Live<P> {
    type Picture = P;

    fn picture(&mut self, source: SourceId, slot: Slot) -> Option<P> {
        if !is_the_strih(source) {
            return None;
        }
        if self.last.as_ref().is_none_or(|(last, _)| *last != slot) {
            self.last = Some((slot, self.strih.picture(slot)));
            // Whoever is on the air: before a service somebody can still do something about it.
            self.dante.look(slot);
        }
        self.last.as_ref()?.1.clone()
    }

    fn signal(&self, source: SourceId) -> Signal {
        if is_the_strih(source) { self.strih.signal() } else { Signal::Off }
    }

    fn sound(&mut self, source: SourceId, slot: Slot) -> [Frame; PICTURE] {
        if is_the_strih(source) { self.dante.sound(slot) } else { [[0.0; 2]; PICTURE] }
    }

    fn inputs(&self) -> Inputs {
        let (picture, sound) = (Some(self.strih.input()), Some(self.dante.input()));
        Inputs { since_ms: self.since_ms, picture, sound }
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::num::NonZeroU32;

    use dlink::{Config, Place};
    use grid_source::{Arrived, Grid};

    use super::*;
    use crate::{Line, Timing};

    const TIMING: Timing = Timing { picture_ms: 893, sound_ms: 147 };
    const FIRST: Slot = Slot(53_956_800_000);

    /// Nothing comes by itself. The test writes the sound, to each sample its number.
    fn live() -> Live<()> {
        let line = Line {
            from: "strih".into(),
            listen: "127.0.0.1:0".parse().unwrap(),
            hold_ms: 20,
            latency_ms: 893,
        };
        let keep = |_: &Arrived| Ok::<_, Infallible>(());
        let strih = Strih::start(line, Grid::new(NonZeroU32::new(30).unwrap()), keep).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let dante = Dante::start(config, Place::Iface("no-such-net".into()), TIMING).unwrap();
        Live::new(strih, dante, 5)
    }

    /// The sound of a slot that is `n` after the first one.
    fn part(n: u64) -> [Frame; PICTURE] {
        std::array::from_fn(|place| [(n as usize * PICTURE + place) as f32, -1.0])
    }

    fn comes(live: &Live<()>, n: u64) {
        live.dante.tape.write(TIMING.begin(Slot(FIRST.0 + n)), &part(n));
    }

    #[test]
    fn the_strih_is_heard_with_its_picture_and_nobody_else() {
        let mut live = live();
        (0..4).for_each(|n| comes(&live, n));
        for n in 0..4 {
            let [pre, pro, post, test] = SourceId::ALL.map(|source| live.sound(source, Slot(FIRST.0 + n)));
            assert!(pro == part(n) && test == pro, "{n}");
            assert!(pre == [[0.0; 2]; PICTURE] && post == pre, "{n}");
        }
    }

    /// Also when the strih is not on the air: that is when somebody can still do something about it.
    #[test]
    fn sound_that_is_not_there_in_time_is_counted() {
        let mut live = live();
        // From when to when it is not there.
        let outages = [0..10, 40..42, 45..46, 100..101];
        let mut counted = Vec::new();
        for n in 0..110 {
            if !outages.iter().any(|outage| outage.contains(&n)) {
                comes(&live, n);
            }
            for source in SourceId::ALL {
                live.picture(source, Slot(FIRST.0 + n));
            }
            counted.push(live.inputs().sound.unwrap().underruns);
        }
        let expected = |n| match n {
            // Nothing has come yet.
            0..40 => 0,
            // It comes and goes: that is one.
            40..100 => 1,
            _ => 2,
        };
        assert_eq!(counted, (0..110).map(expected).collect::<Vec<_>>());
    }
}
