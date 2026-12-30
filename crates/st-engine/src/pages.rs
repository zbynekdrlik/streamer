//! PRE and POST, which `streamer-pages` draws.

use std::collections::VecDeque;
use std::fmt::Display;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dlink::tape::{Tape, place};
use grid_source::Slot;
use st_api::Signal;
use st_beside::pages::{Message, Page};
use st_sound::{Frame, PICTURE};
use tracing::warn;

use crate::dante::{Timing, cut};
use crate::engine::CATCHES_UP;

/// How long after its time a page goes out, in ms, picture and sound alike. The sound of a whole slot has to be there,
/// and it comes up to 32 ms after its time (measured with CEF 158).
const LATER_MS: u32 = 100;

/// So many pictures of a page wait for their time, or for an engine that catches up. When more come, the first one does
/// not wait any longer.
const WAIT: usize = 5 + CATCHES_UP as usize;

/// Two seconds. What is so far from the present has a wrong time, or the clock was set.
const FAR: u64 = 96_000;

/// How both pages look and sound. A copy is the same ones.
pub struct Pages<P>(Arc<Inner<P>>);

struct Inner<P> {
    timing: Timing,
    /// Where the sound of the last slot began that was asked for.
    present: AtomicU64,
    pre: Kept<P>,
    post: Kept<P>,
}

struct Kept<P> {
    looks: Mutex<Looks<P>>,
    tape: Tape,
}

struct Looks<P> {
    /// By the place of the sound that belongs to them.
    waiting: VecDeque<(u64, P)>,
    /// It stays until the next one, whatever happens to `streamer-pages`.
    shown: Option<P>,
    works: bool,
    /// It has an address. What still comes from one that had one is not wanted.
    is_there: bool,
    /// The last picture could not be kept.
    is_refused: bool,
}

impl<P> Clone for Pages<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<P> Default for Kept<P> {
    fn default() -> Self {
        let (waiting, shown) = Default::default();
        let looks = Looks { waiting, shown, works: false, is_there: true, is_refused: false };
        Self { looks: Mutex::new(looks), tape: Tape::default() }
    }
}

impl<P: Clone> Pages<P> {
    /// The most pictures that it holds at once.
    pub const HOLDS: usize = 2 * (WAIT + 1);

    /// `picture_ms` is how long after its slot the engine makes a picture.
    pub fn new(picture_ms: u32) -> Self {
        let timing = Timing { picture_ms, sound_ms: LATER_MS };
        let present = AtomicU64::new(0);
        Self(Arc::new(Inner { timing, present, pre: Kept::default(), post: Kept::default() }))
    }

    /// Notes what `streamer-pages` says, or that it is gone. `keep` copies the planes of a picture to where it waits for
    /// its turn, or says why they cannot be used.
    pub fn hear<E: Display>(&self, message: Option<Message>, keep: impl FnOnce(&[u8]) -> Result<P, E>) {
        match message {
            Some(Message::Picture { page, at_ns, planes }) => self.of(page).draw(at_ns, keep(&planes)),
            Some(Message::Sound { page, at_ns, frames }) => {
                let (at, present) = (place(at_ns), self.0.present.load(Ordering::Relaxed));
                // The tape would forget the right sound for it.
                if at.abs_diff(present) <= FAR {
                    self.of(page).tape.write(at, &frames);
                }
            }
            Some(Message::Lives { works: [pre, post] }) => self.work(pre, post),
            None => self.work(false, false),
        }
    }

    /// Whether PRE and POST have an address. One that has none is black.
    pub fn are(&self, there: [bool; 2]) {
        for (page, is_there) in [&self.0.pre, &self.0.post].into_iter().zip(there) {
            let looks = &mut *page.looks();
            looks.is_there = is_there;
            if !is_there {
                looks.waiting.clear();
                looks.shown = None;
            }
        }
    }

    /// How a page looks in the picture of this slot. To be asked in the order of the slots.
    pub fn picture(&self, page: Page, slot: Slot) -> Option<P> {
        // The nearest one, so that the picture is at most half a slot from its sound.
        let until = self.begin(slot) + PICTURE as u64 / 2;
        let looks = &mut *self.of(page).looks();
        // One with a wrong time goes out now. The page can stand still, so another one does not have to come.
        let is_due = |(at, _): &mut (u64, P)| *at <= until || *at - until > FAR;
        while let Some((_, picture)) = looks.waiting.pop_front_if(is_due) {
            looks.shown = Some(picture);
        }
        looks.shown.clone()
    }

    pub fn sound(&self, page: Page, slot: Slot) -> [Frame; PICTURE] {
        cut(&self.of(page).tape, self.begin(slot))
    }

    fn begin(&self, slot: Slot) -> u64 {
        let begin = self.0.timing.begin(slot);
        self.0.present.store(begin, Ordering::Relaxed);
        begin
    }

    pub fn signal(&self, page: Page) -> Signal {
        let looks = self.of(page).looks();
        match (&looks.shown, looks.works) {
            (None, _) => Signal::Off,
            (Some(_), true) => Signal::Ok,
            (Some(_), false) => Signal::Lost,
        }
    }

    fn of(&self, page: Page) -> &Kept<P> {
        match page {
            Page::Pre => &self.0.pre,
            Page::Post => &self.0.post,
        }
    }

    fn work(&self, pre: bool, post: bool) {
        self.0.pre.looks().works = pre;
        self.0.post.looks().works = post;
    }
}

impl<P> Kept<P> {
    fn draw<E: Display>(&self, at_ns: i64, picture: Result<P, E>) {
        let (at, looks) = (place(at_ns), &mut *self.looks());
        if !looks.is_there {
            return;
        }
        let was_refused = std::mem::replace(&mut looks.is_refused, picture.is_err());
        match picture {
            Ok(picture) => {
                // Those from after it are from before the clock was set back.
                while looks.waiting.pop_back_if(|(later, _)| *later >= at).is_some() {}
                if looks.waiting.len() == WAIT {
                    looks.shown = looks.waiting.pop_front().map(|(_, picture)| picture);
                }
                looks.waiting.push_back((at, picture));
            }
            Err(e) if !was_refused => warn!("a picture of a page cannot be used: {e}"),
            Err(_) => {}
        }
    }

    fn looks(&self) -> MutexGuard<'_, Looks<P>> {
        // It is whole after every step.
        self.looks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;

    const FIRST: Slot = Slot(53_956_800_000);
    const MS: i64 = 1_000_000;

    /// When the engine makes the picture of the slot that is `n` after the first one, in ns.
    fn made(n: u64) -> i64 {
        (FIRST.0 + n) as i64 * 100 * MS / 3 + 893 * MS
    }

    fn draws(pages: &Pages<u8>, page: Page, at_ns: i64, picture: u8) {
        let message = Message::Picture { page, at_ns, planes: vec![picture] };
        pages.hear(Some(message), |planes| Ok::<_, String>(planes[0]));
    }

    fn says(pages: &Pages<u8>, message: Option<Message>) {
        pages.hear(message, |_| Err("not a picture"));
    }

    fn shown(pages: &Pages<u8>, page: Page, slots: impl Iterator<Item = u64>) -> Vec<Option<u8>> {
        slots.map(|n| pages.picture(page, Slot(FIRST.0 + n))).collect()
    }

    #[test]
    fn a_picture_goes_out_at_its_time_and_stays() {
        let pages = Pages::new(893);
        for (after_ms, picture) in [(-100 - 17, 1), (-100 + 16, 2), (-100 + 17, 3), (150, 4)] {
            draws(&pages, Page::Post, made(1) + after_ms * MS, picture);
        }
        // The slots begin at 0, 33, 67, ... ms: the one that is nearest is shown.
        let of_post = [None, Some(2), Some(3), Some(3), Some(3), Some(3), Some(3), Some(3), Some(4), Some(4)];
        let first = shown(&pages, Page::Post, 0..1);
        assert!(first == [None] || first == [Some(1)], "17 ms before it is between both");
        assert_eq!(shown(&pages, Page::Post, 1..10), of_post[1..]);
        assert_eq!(shown(&pages, Page::Pre, 0..10), [None; 10]);
    }

    #[test]
    fn sound_goes_out_with_the_picture_of_the_same_time() {
        let pages = Pages::new(893);
        assert_eq!(shown(&pages, Page::Pre, 0..1), [None]);
        let begins = made(3) - 100 * MS;
        let frames: Vec<Frame> = (0..2 * PICTURE).map(|n| [n as f32, 1.0]).collect();
        for (n, packet) in frames.chunks(480).enumerate() {
            let at_ns = begins + n as i64 * 10 * MS;
            says(&pages, Some(Message::Sound { page: Page::Pre, at_ns, frames: packet.to_vec() }));
        }
        let sound = |page, n| pages.sound(page, Slot(FIRST.0 + n)).to_vec();
        let silence = vec![[0.0; 2]; PICTURE];
        assert_eq!([sound(Page::Pre, 2), sound(Page::Pre, 5)], [silence.clone(), silence.clone()]);
        assert_eq!([sound(Page::Pre, 3), sound(Page::Pre, 4)].concat(), frames);
        assert_eq!([sound(Page::Post, 3), sound(Page::Post, 4)], [silence.clone(), silence]);
    }

    #[test]
    fn sound_with_a_wrong_time_does_not_take_the_place_of_the_right_one() {
        let pages = Pages::new(893);
        let sounds = |n: u64, level| {
            let (at_ns, frames) = (made(n) - 100 * MS, vec![[level; 2]; PICTURE]);
            says(&pages, Some(Message::Sound { page: Page::Post, at_ns, frames }));
        };
        let heard = |n| pages.sound(Page::Post, Slot(FIRST.0 + n))[800];
        assert_eq!(heard(0), [0.0; 2]);
        sounds(2, 0.5);
        for wrong in [600, 108_000, 1_000_000] {
            sounds(wrong, 0.9);
        }
        sounds(3, 0.6);
        assert_eq!([heard(2), heard(3)], [[0.5; 2], [0.6; 2]]);
    }

    #[test]
    fn the_last_picture_stays_when_the_page_is_gone() {
        let pages = Pages::new(893);
        let signals = || [Page::Pre, Page::Post].map(|page| pages.signal(page));
        let lives = |pre, post| Some(Message::Lives { works: [pre, post] });
        says(&pages, lives(true, true));
        assert_eq!(signals(), [Signal::Off; 2], "nothing was drawn yet");
        draws(&pages, Page::Pre, 0, 7);
        assert_eq!(shown(&pages, Page::Pre, 0..1), [Some(7)]);
        assert_eq!(signals(), [Signal::Ok, Signal::Off]);
        says(&pages, lives(false, true));
        assert_eq!(signals(), [Signal::Lost, Signal::Off]);
        says(&pages, lives(true, false));
        assert_eq!(signals(), [Signal::Ok, Signal::Off]);
        says(&pages, None);
        assert_eq!(signals(), [Signal::Lost, Signal::Off]);
        assert_eq!(shown(&pages, Page::Pre, 1..2), [Some(7)]);
    }

    #[test]
    fn a_page_without_an_address_is_black() {
        let pages = Pages::new(893);
        says(&pages, Some(Message::Lives { works: [true, true] }));
        let draws = |n, picture| {
            for page in [Page::Pre, Page::Post] {
                draws(&pages, page, made(n) - 100 * MS, picture);
            }
        };
        let both =
            |n| [Page::Pre, Page::Post].map(|page| (shown(&pages, page, n..n + 1)[0], pages.signal(page)));
        draws(0, 1);
        assert_eq!(both(0), [(Some(1), Signal::Ok); 2]);
        // One waits for its time, and one comes that was on its way.
        draws(2, 2);
        pages.are([false, true]);
        draws(3, 3);
        assert_eq!(both(1), [(None, Signal::Off), (Some(1), Signal::Ok)]);
        assert_eq!(both(3), [(None, Signal::Off), (Some(3), Signal::Ok)]);
        pages.are([true, true]);
        assert_eq!(both(4), [(None, Signal::Off), (Some(3), Signal::Ok)]);
        draws(5, 4);
        assert_eq!(both(5), [(Some(4), Signal::Ok); 2]);
    }

    #[test]
    fn pictures_with_a_wrong_time_do_not_stop_the_page() {
        let pages = Pages::new(893);
        // More than wait, and all of them soon.
        for n in 0..=WAIT as u8 {
            draws(&pages, Page::Pre, made(20 + u64::from(n)), n);
        }
        assert_eq!(shown(&pages, Page::Pre, 0..2), [Some(0); 2]);
        // The clock was set back a little: what was to come later is of no use.
        draws(&pages, Page::Pre, made(1), 101);
        draws(&pages, Page::Pre, made(1), 102);
        assert_eq!(shown(&pages, Page::Pre, 2..100).iter().filter(|it| **it != Some(102)).count(), 2);
        // Far in the future. It would wait for an hour, and the page stands still meanwhile.
        for (slot, picture) in [(100, 103), (101, 104)] {
            draws(&pages, Page::Pre, made(108_000 + slot), picture);
            assert_eq!(shown(&pages, Page::Pre, slot..slot + 1), [Some(picture)]);
        }
        // Its clock is right again, or the one of the engine was set back by a minute.
        draws(&pages, Page::Pre, made(102), 105);
        assert_eq!(shown(&pages, Page::Pre, 104..107), [Some(104), Some(105), Some(105)]);
        draws(&pages, Page::Pre, made(1902), 106);
        assert_eq!(shown(&pages, Page::Pre, 107..108), [Some(106)]);
    }

    #[test]
    fn two_seconds_are_not_far() {
        for (more, is_far) in [(FAR, false), (FAR + 1, true)] {
            let pages = Pages::new(893);
            let at_ns = |place: u64| place as i64 * 62_500 / 3;
            let present = pages.begin(FIRST);
            draws(&pages, Page::Pre, at_ns(present + PICTURE as u64 / 2 + more), 1);
            assert_eq!(shown(&pages, Page::Pre, 0..1), [is_far.then_some(1)], "{more}");
            for at in [present - more, present + more] {
                says(
                    &pages,
                    Some(Message::Sound { page: Page::Post, at_ns: at_ns(at), frames: vec![[1.0; 2]] }),
                );
                let is_kept = cut(&pages.of(Page::Post).tape, at)[0] == [1.0; 2];
                assert_eq!(is_kept, !is_far, "{more}");
            }
        }
    }

    /// The engine asks for each slot afterwards.
    #[test]
    fn a_moving_page_loses_no_picture_in_a_short_stall_of_the_engine() {
        let pages = Pages::new(893);
        let comes = |n: u64| draws(&pages, Page::Pre, made(n), n as u8);
        // Each goes out three slots later.
        let goes_out = |slots: Range<u64>| {
            let pictures: Vec<_> = slots.clone().map(|n| Some(n as u8 - 3)).collect();
            assert_eq!(shown(&pages, Page::Pre, slots), pictures);
        };
        for n in 0..20 {
            comes(n);
            if n >= 3 {
                goes_out(n..n + 1);
            }
        }
        // Six slots pass, and it is the turn of the seventh.
        (20..27).for_each(comes);
        goes_out(20..27);
    }

    #[test]
    fn it_holds_no_more_than_it_says() {
        let (pages, picture) = (Pages::new(893), Arc::new(()));
        for n in 0..3 * WAIT as u64 {
            for page in [Page::Pre, Page::Post] {
                let message = Message::Picture { page, at_ns: made(n), planes: Vec::new() };
                pages.hear(Some(message), |_| Ok::<_, String>(Arc::clone(&picture)));
            }
        }
        // Of each page the one that is shown and 11 that wait. One takes 4 MB of memory that is never given back.
        assert_eq!((Arc::strong_count(&picture) - 1, Pages::<Arc<()>>::HOLDS), (24, 24));
    }

    /// A page that is always wrong would fill the log.
    #[test]
    fn a_wrong_picture_is_told_once() {
        let log = Arc::<Mutex<Vec<u8>>>::default();
        let to = Arc::clone(&log);
        let subscriber = tracing_subscriber::fmt().with_writer(move || Log(Arc::clone(&to))).finish();
        let told =
            || String::from_utf8(log.lock().unwrap().clone()).unwrap().matches("cannot be used").count();
        tracing::subscriber::with_default(subscriber, || {
            let pages = Pages::new(893);
            let wrong = |at_ns| Message::Picture { page: Page::Pre, at_ns, planes: Vec::new() };
            (0..3).for_each(|at_ns| says(&pages, Some(wrong(at_ns))));
            assert_eq!(told(), 1);
            draws(&pages, Page::Pre, 3, 1);
            says(&pages, Some(wrong(4)));
            assert_eq!(told(), 2, "there was a right one between them");
        });
    }

    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_picture_that_cannot_be_used_is_left_out() {
        let pages = Pages::new(893);
        draws(&pages, Page::Pre, 0, 1);
        says(&pages, Some(Message::Picture { page: Page::Pre, at_ns: 1, planes: Vec::new() }));
        assert_eq!(shown(&pages, Page::Pre, 0..1), [Some(1)]);
        draws(&pages, Page::Pre, 2, 3);
        assert_eq!(shown(&pages, Page::Pre, 1..2), [Some(3)]);
    }
}
