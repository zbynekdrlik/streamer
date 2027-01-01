use std::cmp::Ordering;
use std::collections::VecDeque;

use st_sound::Frame;

/// So many pieces wait at most, some six seconds. More come only when nobody reads.
const WAITING: usize = 300;

/// The sound that waits for its time. Each sample has its place.
#[derive(Default)]
pub struct Track {
    /// Where each piece begins, one after the other.
    pieces: VecDeque<(i64, Vec<Frame>)>,
    /// Something was heard, or should have been.
    has_begun: bool,
    /// Up to here it was read.
    known: i64,
}

impl Track {
    pub fn write(&mut self, at: i64, frames: Vec<Frame>) {
        if self.pieces.len() == WAITING {
            self.pieces.pop_front();
        }
        self.pieces.push_back((at, frames));
    }

    /// From now on silence is a hole, also when nothing was heard yet.
    pub fn begins(&mut self) {
        self.has_begun = true;
    }

    /// Fills `sound` from this place on, with silence where there is none, and says how many samples of it are such a hole.
    /// What is before the first sound of all is none, and neither is what was read already: it was heard, or counted. What
    /// is read is gone.
    pub fn read(&mut self, from: i64, sound: &mut [Frame]) -> u64 {
        sound.fill([0.0; 2]);
        let length = sound.len() as i64;
        // Up to there it is there, or need not be.
        let mut whole = (self.known - from).clamp(0, length) as usize;
        self.known = self.known.max(from + length);
        let mut holes = 0;
        while let Some((at, frames)) = self.pieces.front() {
            let end = at + frames.len() as i64;
            let place = |at: i64| (at - from).clamp(0, length) as usize;
            let (begins, ends) = (place(*at), place(end));
            if begins == sound.len() {
                break;
            }
            if begins < ends {
                let first = (from + begins as i64 - at) as usize;
                sound[begins..ends].copy_from_slice(&frames[first..first + ends - begins]);
                if std::mem::replace(&mut self.has_begun, true) {
                    holes += begins.saturating_sub(whole);
                }
                whole = whole.max(ends);
            }
            match end.cmp(&(from + length)) {
                Ordering::Greater => break,
                _ => self.pieces.pop_front(),
            };
        }
        if self.has_begun {
            holes += sound.len() - whole;
        }
        holes as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each sample has its place as its value.
    fn piece(from: i64, length: i64) -> Vec<Frame> {
        (from..from + length).map(|n| [n as f32, -n as f32]).collect()
    }

    fn read(track: &mut Track, from: i64, length: usize) -> (Vec<i64>, u64) {
        let mut sound = vec![[7.0; 2]; length];
        let holes = track.read(from, &mut sound);
        (sound.into_iter().map(|[left, _]| left as i64).collect(), holes)
    }

    #[test]
    fn what_is_written_is_read_at_its_place() {
        let mut track = Track::default();
        for at in [100, 110, 120] {
            track.write(at, piece(at, 10));
        }
        assert_eq!(read(&mut track, 103, 4), ((103..107).collect(), 0));
        assert_eq!(read(&mut track, 107, 15), ((107..122).collect(), 0));
        assert_eq!(read(&mut track, 122, 10), ((122..130).chain([0, 0]).collect(), 2));
    }

    #[test]
    fn a_hole_is_as_long_as_it_was() {
        let mut track = Track::default();
        track.write(100, piece(100, 10));
        track.write(115, piece(115, 5));
        assert_eq!(
            read(&mut track, 104, 14),
            ([104, 105, 106, 107, 108, 109, 0, 0, 0, 0, 0, 115, 116, 117].into(), 5)
        );
        // It comes too late.
        track.write(120, piece(120, 3));
        assert_eq!(read(&mut track, 130, 3), (vec![0; 3], 3));
        track.write(133, piece(133, 3));
        assert_eq!(read(&mut track, 133, 3), ((133..136).collect(), 0));
    }

    #[test]
    fn nothing_is_missing_before_it_begins() {
        let mut track = Track::default();
        assert_eq!(read(&mut track, 90, 5), (vec![0; 5], 0));
        track.write(100, piece(100, 10));
        assert_eq!(read(&mut track, 95, 3), (vec![0; 3], 0));
        assert_eq!(read(&mut track, 98, 4), ([0, 0, 100, 101].into(), 0));
        let mut track = Track::default();
        track.begins();
        assert_eq!(read(&mut track, 90, 5), (vec![0; 5], 5));
    }

    #[test]
    fn what_is_read_again_is_no_hole() {
        let mut track = Track::default();
        track.write(100, piece(100, 10));
        assert_eq!(read(&mut track, 100, 14), ((100..110).chain([0; 4]).collect(), 4));
        // It came too late, and is heard now.
        track.write(110, piece(110, 6));
        assert_eq!(read(&mut track, 106, 6), (vec![0, 0, 0, 0, 110, 111], 0));
        assert_eq!(read(&mut track, 112, 6), (vec![112, 113, 114, 115, 0, 0], 2));
    }

    #[test]
    fn it_does_not_grow_when_nobody_reads() {
        let mut track = Track::default();
        for n in 0..1000 {
            track.write(n * 10, piece(n * 10, 10));
        }
        assert_eq!(track.pieces.len(), WAITING);
        assert_eq!(read(&mut track, 9_990, 5), ((9_990..9_995).collect(), 0));
    }
}
