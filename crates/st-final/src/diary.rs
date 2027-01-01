//! What the log has to hear of the output.

use st_beside::back::{Comes, Counts};

/// Slots in a second.
const SECOND: u64 = 30;

/// A value that is told when it is another one.
#[derive(Default)]
pub struct Last<T>(T);

impl<T: PartialEq> Last<T> {
    pub fn is_new(&mut self, now: T) -> bool {
        let is_new = self.0 != now;
        self.0 = now;
        is_new
    }
}

/// What the log knows.
#[derive(Default)]
pub struct Diary {
    comes: Last<Comes>,
    told: Counts,
    turns: u64,
}

impl Diary {
    /// What comes in this slot, when that is something else than before.
    pub fn comes(&mut self, comes: Comes) -> Option<&'static str> {
        self.comes.is_new(comes).then_some(match comes {
            Comes::No => "nothing of the output comes",
            Comes::FromEngine => "the output is what the engine writes, nothing is broadcast",
            Comes::FromRestreamer => "the output is what restreamer gives back",
        })
    }

    /// What was wrong in the last second, once a second at most.
    pub fn faults(&mut self, counts: Counts) -> Option<String> {
        self.turns += 1;
        if !self.turns.is_multiple_of(SECOND) {
            return None;
        }
        let before = std::mem::replace(&mut self.told, counts);
        let [unseen, missing, late, silent] = [
            (
                counts.unseen,
                before.unseen,
                "slots had no time on this computer, and nobody knows what was in them",
            ),
            (counts.missing, before.missing, "pictures missing"),
            (counts.late, before.late, "late"),
            (counts.silent_ms(), before.silent_ms(), "ms without sound"),
        ]
        .map(|(now, before, what)| {
            now.checked_sub(before).filter(|new| *new != 0).map(|new| format!("{new} {what}"))
        });
        let faults: Vec<_> = [missing, late, silent].into_iter().flatten().collect();
        let faults = (!faults.is_empty()).then(|| format!("the output had faults: {}", faults.join(", ")));
        let all: Vec<_> = [faults, unseen].into_iter().flatten().collect();
        (!all.is_empty()).then(|| all.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_is_told_when_it_is_something_else() {
        let mut diary = Diary::default();
        let told = [Comes::No, Comes::FromEngine, Comes::FromEngine, Comes::FromRestreamer, Comes::No];
        let told = told.map(|comes| diary.comes(comes).map(|words| words.split_once(' ').unwrap().1));
        let [engine, restreamer, nothing] = [
            "output is what the engine writes, nothing is broadcast",
            "output is what restreamer gives back",
            "of the output comes",
        ];
        assert_eq!(told, [None, Some(engine), None, Some(restreamer), Some(nothing)]);
    }

    #[test]
    fn faults_are_told_once_a_second() {
        let mut diary = Diary::default();
        let mut second = |counts: Counts| {
            let told: Vec<_> = (0..SECOND).map(|_| diary.faults(counts)).collect();
            assert!(told[..SECOND as usize - 1].iter().all(Option::is_none), "{told:?}");
            told.into_iter().next_back().flatten()
        };
        let mut counts = Counts { pictures: 30, ..Counts::default() };
        assert_eq!(second(counts), None);
        counts.missing = 2;
        assert_eq!(second(counts).unwrap(), "the output had faults: 2 pictures missing");
        assert_eq!(second(counts), None);
        counts = Counts { missing: 3, late: 4, silent: 480, unseen: 5, ..counts };
        let unseen = "5 slots had no time on this computer, and nobody knows what was in them";
        let all = format!("the output had faults: 1 pictures missing, 4 late, 10 ms without sound; {unseen}");
        assert_eq!(second(counts).unwrap(), all);
        counts.unseen = 10;
        assert_eq!(second(counts).unwrap(), unseen);
    }
}
