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
