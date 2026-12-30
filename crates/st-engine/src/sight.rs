//! What goes out in the size of the sources, for `streamer-ndi`.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use grid_source::Slot;
use st_beside::sight::{Seen, Sights};
use st_card::Held;
use st_picture::{Error, Picture, Plain, Plan, Share};
use tracing::error;

/// The picture of a source, kept for as long as this is there.
pub trait Kept: Clone + Send + 'static {
    fn picture(&self) -> Result<Picture<'_>, Error>;
}

impl Kept for Held {
    fn picture(&self) -> Result<Picture<'_>, Error> {
        self.picture()
    }
}

/// What goes out in a slot: a source, and in a fade the one that comes with its share.
struct Shown<P> {
    slot: Slot,
    first: P,
    fade: Option<(P, Share)>,
}

/// The processor draws it, on a thread of its own: the broadcast does not wait for it.
pub struct Painter<P> {
    sights: Sights,
    /// Always there until the end, as the thread.
    to: Option<SyncSender<Shown<P>>>,
    thread: Option<JoinHandle<()>>,
}

impl<P: Kept> Painter<P> {
    /// So many pictures of a source it holds at most.
    pub const HOLDS: usize = 2;

    pub fn start(sights: Sights) -> io::Result<Self> {
        // None waits, so that it holds only what it draws.
        let (to, comes) = sync_channel(0);
        let theirs = sights.clone();
        let thread = thread::Builder::new().name("sights".into()).spawn(move || paint(&comes, &theirs))?;
        Ok(Self { sights, to: Some(to), thread: Some(thread) })
    }

    /// While somebody takes it. It is left out when the last one is not drawn yet.
    pub fn show(&self, slot: Slot, first: &P, fade: Option<(&P, Share)>) {
        if let Some(to) = self.to.as_ref().filter(|_| self.sights.receiver_count() > 0) {
            let fade = fade.map(|(second, share)| (second.clone(), share));
            let _ = to.try_send(Shown { slot, first: first.clone(), fade });
        }
    }
}

impl<P> Drop for Painter<P> {
    /// What it holds can be the memory of a card, which has to be let go before the program ends.
    fn drop(&mut self) {
        self.to = None;
        if self.thread.take().is_some_and(|thread| thread.join().is_err()) {
            error!("the thread of the picture for the network broke down");
        }
    }
}

fn paint<P: Kept>(comes: &Receiver<Shown<P>>, sights: &Sights) {
    for shown in comes {
        match shown.drawn() {
            // The last one who takes it may have left just now.
            Ok(seen) => drop(sights.send(Arc::new(seen))),
            Err(e) => return error!("the network has no picture any more: {e}"),
        }
    }
}

impl<P: Kept> Shown<P> {
    fn drawn(&self) -> Result<Seen, Error> {
        let fade = self.fade.as_ref().map(|(second, share)| second.picture().map(|second| (second, *share)));
        let plan = Plan { first: self.first.picture()?, fade: fade.transpose()? };
        let mut plain = Plain::of(plan.first.size())?;
        plain.draw(&plan)?;
        let [width, height] = [plain.size().width(), plain.size().height()].map(|side| side as u32);
        Ok(Seen { slot: self.slot.0 as i64, width, height, pixels: plain.into_bytes() })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use st_beside::sight::sights;
    use st_picture::Size;
    use tokio::sync::broadcast::Receiver;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);

    /// A source of one colour, whose picture can be looked at only while nobody has the lock.
    #[derive(Clone)]
    struct Grey {
        bytes: Vec<u8>,
        height: usize,
        lock: Arc<Mutex<()>>,
    }

    fn grey(level: u8, height: usize) -> Grey {
        Grey { bytes: vec![level; 8 * height], height, lock: Arc::default() }
    }

    impl Kept for Grey {
        fn picture(&self) -> Result<Picture<'_>, Error> {
            let _open = self.lock.lock().unwrap();
            Picture::in_one(Size::new(4, self.height)?, &self.bytes)
        }
    }

    /// Slot after slot is shown until one comes. Gives it, and the number of the last slot.
    fn first_seen(
        painter: &Painter<Grey>,
        takes: &mut Receiver<Arc<Seen>>,
        from: u64,
        it: &Grey,
    ) -> (Seen, u64) {
        let end = Instant::now() + LIMIT;
        for slot in from.. {
            painter.show(Slot(slot), it, Some((&grey(200, it.height), Share::of(1, 4))));
            thread::sleep(Duration::from_millis(1));
            if let Ok(seen) = takes.try_recv() {
                return ((*seen).clone(), slot);
            }
            assert!(Instant::now() < end, "nothing comes");
        }
        unreachable!()
    }

    #[test]
    fn whoever_takes_it_sees_what_goes_out() {
        let sights = sights();
        let painter = Painter::start(sights.clone()).unwrap();
        let mut takes = sights.subscribe();
        let (seen, last) = first_seen(&painter, &mut takes, 7, &grey(100, 2));
        assert!((7..=last as i64).contains(&seen.slot), "{seen:?}");
        assert_eq!((seen.width, seen.height, seen.pixels), (4, 2, vec![125; 12]));
    }

    #[test]
    fn the_broadcast_does_not_wait_for_it() {
        let sights = sights();
        let painter = Painter::start(sights.clone()).unwrap();
        let mut takes = sights.subscribe();
        let it = grey(100, 2);
        let (_, last) = first_seen(&painter, &mut takes, 1, &it);
        while takes.try_recv().is_ok() {}
        let lock = Arc::clone(&it.lock);
        let closed = lock.lock().unwrap();
        // The first one that it takes stands, and the others are left out.
        let shown = last + 1..last + 101;
        for slot in shown.clone() {
            painter.show(Slot(slot), &it, None);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(takes.try_recv().is_err());
        assert!(Arc::strong_count(&it.lock) <= 3, "it holds more than one");
        drop(closed);
        let (seen, _) = first_seen(&painter, &mut takes, shown.end, &it);
        assert!(shown.contains(&(seen.slot as u64)), "{seen:?}");
        let (seen, _) = first_seen(&painter, &mut takes, shown.end + 1000, &it);
        assert!(seen.slot as u64 >= shown.end, "{seen:?}");
    }

    #[test]
    fn nothing_is_held_while_nobody_takes_it() {
        let painter = Painter::start(sights()).unwrap();
        let it = grey(100, 2);
        let _closed = it.lock.lock().unwrap();
        for slot in 0..20 {
            painter.show(Slot(slot), &it, None);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(Arc::strong_count(&it.lock), 1);
    }

    #[test]
    fn its_end_lets_go_of_what_it_holds() {
        let sights = sights();
        let painter = Painter::start(sights.clone()).unwrap();
        let _takes = sights.subscribe();
        let it = grey(100, 2);
        let lock = Arc::clone(&it.lock);
        let closed = lock.lock().unwrap();
        let end = Instant::now() + LIMIT;
        while Arc::strong_count(&lock) < 3 {
            assert!(Instant::now() < end, "it takes none");
            painter.show(Slot(1), &it, None);
        }
        let ends = thread::spawn(move || drop(painter));
        thread::sleep(Duration::from_millis(50));
        assert!(!ends.is_finished(), "it still draws");
        drop(closed);
        ends.join().unwrap();
        assert_eq!(Arc::strong_count(&lock), 2);
    }

    #[test]
    fn a_picture_that_cannot_be_drawn_ends_only_this() {
        let sights = sights();
        let painter = Painter::start(sights.clone()).unwrap();
        let _takes = sights.subscribe();
        let end = Instant::now() + LIMIT;
        while !painter.thread.as_ref().unwrap().is_finished() {
            painter.show(Slot(1), &grey(100, 3), None);
            assert!(Instant::now() < end, "it goes on");
        }
        painter.show(Slot(2), &grey(100, 2), None);
    }
}
