use grid_source::Slot;
use st_api::{DanteOutput, Inputs, Signal, SourceId};
use st_beside::pages::Page;
use st_sound::{Frame, PICTURE};

use crate::dante::Dante;
use crate::engine::Sources;
use crate::marker::{Need, Twin};
use crate::pages::Pages;
use crate::strih::Strih;

/// What a stream computer has on the rig. The program of the strih is PRO, and with a marker TEST. PRE and POST are
/// pages.
pub struct Live<P> {
    strih: Strih<Twin<P>>,
    need: Need,
    dante: Dante,
    pages: Pages<P>,
    since_ms: u64,
    /// What the strih had for the slot that was asked for last. It counts each question.
    last: Option<(Slot, Option<Twin<P>>)>,
}

impl<P: Clone + Send + 'static> Live<P> {
    /// `need` is told when TEST is asked for. `since_ms` is when the strih and Dante began, for the counts.
    pub fn new(strih: Strih<Twin<P>>, need: Need, dante: Dante, pages: Pages<P>, since_ms: u64) -> Self {
        Self { strih, need, dante, pages, since_ms, last: None }
    }
}

/// Who makes a source.
enum Maker {
    Strih,
    Page(Page),
    Nobody,
}

fn maker(source: SourceId) -> Maker {
    match source {
        SourceId::Pro | SourceId::Test => Maker::Strih,
        SourceId::Pre => Maker::Page(Page::Pre),
        SourceId::Post => Maker::Page(Page::Post),
        SourceId::Unknown => Maker::Nobody,
    }
}

impl<P: Clone + Send + 'static> Sources for Live<P> {
    type Picture = P;

    fn picture(&mut self, source: SourceId, slot: Slot) -> Option<P> {
        match maker(source) {
            Maker::Strih => {
                if self.last.as_ref().is_none_or(|(last, _)| *last != slot) {
                    self.last = Some((slot, self.strih.picture(slot)));
                    // Whoever is on the air: before a service somebody can still do something about it.
                    self.dante.look(slot);
                }
                let Twin { plain, marked } = self.last.as_ref()?.1.clone()?;
                if source != SourceId::Test {
                    return Some(plain);
                }
                self.need.tell(slot);
                // Those that came before it was needed have none.
                Some(marked.unwrap_or(plain))
            }
            Maker::Page(page) => self.pages.picture(page, slot),
            Maker::Nobody => None,
        }
    }

    fn signal(&self, source: SourceId) -> Signal {
        match maker(source) {
            Maker::Strih => self.strih.signal(),
            Maker::Page(page) => self.pages.signal(page),
            Maker::Nobody => Signal::Off,
        }
    }

    fn sound(&mut self, source: SourceId, slot: Slot) -> [Frame; PICTURE] {
        match maker(source) {
            Maker::Strih => self.dante.sound(slot),
            Maker::Page(page) => self.pages.sound(page, slot),
            Maker::Nobody => [[0.0; 2]; PICTURE],
        }
    }

    fn goes_after(&mut self, sound_ms: u32, slot: Slot) {
        self.dante.goes_after(sound_ms, slot);
    }

    fn went_out(&mut self, slot: Slot, sound: &[Frame; PICTURE]) {
        self.dante.went_out(slot, sound);
    }

    fn back(&self) -> Option<DanteOutput> {
        self.dante.back()
    }

    fn has_pages(&mut self, there: [bool; 2]) {
        self.pages.are(there);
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
    use st_beside::pages::Message;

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
        let keep = |_: &Arrived| Ok::<_, Infallible>(Twin { plain: (), marked: None });
        let strih = Strih::start(line, Grid::new(NonZeroU32::new(30).unwrap()), keep).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let config = Config::new("streamer-test", folder.path().join("dante.toml")).rx(["L", "R"]);
        let sends = ["PGM L", "PGM R"].map(String::from).into();
        let dante = Dante::start(config, Place::Iface("no-such-net".into()), TIMING, sends).unwrap();
        Live::new(strih, Need::default(), dante, Pages::new(TIMING.picture_ms), 5)
    }

    /// The sound of a slot that is `n` after the first one.
    fn part(n: u64) -> [Frame; PICTURE] {
        std::array::from_fn(|place| [(n as usize * PICTURE + place) as f32, -1.0])
    }

    fn comes(live: &Live<()>, n: u64) {
        live.dante.tape.write(TIMING.heard(Slot(FIRST.0 + n)), &part(n));
    }

    #[test]
    fn a_page_is_seen_and_heard_as_itself() {
        let mut live = live();
        // The pages know the present by the slots.
        assert_eq!(live.sound(SourceId::Pre, Slot(FIRST.0 - 1)), [[0.0; 2]; PICTURE]);
        let at_ns = (FIRST.0 as i64 * 100 / 3 + 793) * 1_000_000;
        for (page, level) in [(Page::Pre, 0.25), (Page::Post, 0.5)] {
            let picture = Message::Picture { page, at_ns, planes: Vec::new() };
            let sound = Message::Sound { page, at_ns, frames: vec![[level; 2]; PICTURE] };
            for message in [picture, sound, Message::Lives { works: [true; 2] }] {
                live.pages.hear(Some(message), |_| Ok::<_, Infallible>(()));
            }
        }
        let sources = [SourceId::Pre, SourceId::Pro, SourceId::Post, SourceId::Test, SourceId::Unknown];
        assert_eq!(sources.map(|it| live.sound(it, FIRST)[PICTURE - 1][0]), [0.25, 0.0, 0.5, 0.0, 0.0]);
        assert_eq!(sources.map(|it| live.picture(it, FIRST).is_some()), [true, false, true, false, false]);
        let signals = [Signal::Ok, Signal::Off, Signal::Ok, Signal::Off, Signal::Off];
        assert_eq!(sources.map(|it| live.signal(it)), signals);
        // Somebody takes the address of PRE away.
        live.has_pages([false, true]);
        assert_eq!(live.signal(SourceId::Pre), Signal::Off);
        assert_eq!(live.signal(SourceId::Post), Signal::Ok);
    }

    #[test]
    fn the_sound_of_the_strih_waits_as_long_as_it_is_told() {
        let mut live = live();
        assert_eq!(live.inputs().sound.unwrap().delay_ms, 147);
        live.goes_after(300, FIRST);
        assert_eq!(live.inputs().sound.unwrap().delay_ms, 300);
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

    #[test]
    fn what_goes_out_goes_back_to_whoever_mixes() {
        let mut live = live();
        live.went_out(FIRST, &part(3));
        let sent = &live.dante.back.as_ref().unwrap().tape;
        assert!(sent.read(TIMING.leaves(FIRST), PICTURE) == part(3));
        assert_eq!(live.back().unwrap().channels, ["PGM L", "PGM R"]);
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
