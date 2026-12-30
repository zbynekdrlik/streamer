use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use st_beside::pages::{Message, Page};
use st_picture::{Error, Size, of_a_page};
use tokio::sync::Notify;
use tokio::time::Instant;

/// A page is drawn five times a second also while nothing in it changes. After this it does not work any more.
const DRAWN: Duration = Duration::from_secs(2);

/// So many pieces of sound wait for the engine, about a second of both pages. The oldest ones go first.
const WAIT: usize = 200;

/// What the engine has to know of both pages. A copy is the same one.
#[derive(Clone, Default)]
pub struct News(Arc<Inner>);

#[derive(Default)]
struct Inner {
    kept: Mutex<Kept>,
    /// There is something to say.
    comes: Notify,
}

#[derive(Default)]
struct Kept {
    /// PRE and POST.
    looks: [Option<Look>; 2],
    sounds: VecDeque<Message>,
}

/// How a page looks.
struct Look {
    /// As it was drawn, to see whether the next picture is another one.
    bgra: Vec<u8>,
    at_ns: i64,
    planes: Vec<u8>,
    is_told: bool,
    drawn: Instant,
}

impl News {
    /// A page was drawn, for this time in ns since 1970.
    pub fn draw(&self, page: Page, at_ns: i64, size: Size, bgra: &[u8], now: Instant) -> Result<(), Error> {
        {
            let mut kept = self.kept();
            if let Some(look) = &mut kept.looks[place(page)]
                && look.bgra == bgra
            {
                look.drawn = now;
                return Ok(());
            }
        }
        // It takes some ms, and the sound does not wait for it.
        let planes = of_a_page(size, bgra)?;
        let look = Look { bgra: bgra.to_vec(), at_ns, planes, is_told: false, drawn: now };
        self.kept().looks[place(page)] = Some(look);
        self.0.comes.notify_one();
        Ok(())
    }

    /// A page is heard from this time on.
    pub fn play(&self, page: Page, at_ns: i64, frames: &[[f32; 2]]) {
        let mut kept = self.kept();
        if kept.sounds.len() == WAIT {
            kept.sounds.pop_front();
        }
        kept.sounds.push_back(Message::Sound { page, at_ns, frames: frames.to_vec() });
        drop(kept);
        self.0.comes.notify_one();
    }

    /// Which of them are drawn: PRE and POST.
    pub(crate) fn work(&self, now: Instant) -> [bool; 2] {
        let is_drawn = |look: &Look| now.duration_since(look.drawn) < DRAWN;
        self.kept().looks.each_ref().map(|look| look.as_ref().is_some_and(is_drawn))
    }

    /// Somebody new listens, who knows nothing yet.
    pub(crate) fn begin(&self) {
        let mut kept = self.kept();
        kept.looks.iter_mut().flatten().for_each(|look| look.is_told = false);
        // Its time is over.
        kept.sounds.clear();
    }

    /// The next one, as soon as there is one. It may be broken off, and only one may ask.
    pub(crate) async fn next(&self) -> Message {
        loop {
            if let Some(message) = self.kept().next() {
                return message;
            }
            self.0.comes.notified().await;
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Kept {
    /// The sound first: it is small, and a late one is a hole.
    fn next(&mut self) -> Option<Message> {
        self.sounds.pop_front().or_else(|| {
            let mut looks = [Page::Pre, Page::Post].into_iter().zip(&mut self.looks);
            looks.find_map(|(page, look)| {
                let look = look.as_mut().filter(|look| !look.is_told)?;
                look.is_told = true;
                Some(Message::Picture { page, at_ns: look.at_ns, planes: look.planes.clone() })
            })
        })
    }
}

fn place(page: Page) -> usize {
    match page {
        Page::Pre => 0,
        Page::Post => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (4, 2);
    const BLACK: [u8; 4 * 2 * 4] = [0; 32];
    const WHITE: [u8; 4 * 2 * 4] = [255; 32];

    fn draw(news: &News, page: Page, at_ns: i64, bgra: &[u8], now: Instant) {
        news.draw(page, at_ns, Size::new(SIZE.0, SIZE.1).unwrap(), bgra, now).unwrap();
    }

    fn next(news: &News) -> Option<Message> {
        news.kept().next()
    }

    fn picture(page: Page, at_ns: i64, bgra: &[u8]) -> Option<Message> {
        let planes = of_a_page(Size::new(SIZE.0, SIZE.1).unwrap(), bgra).unwrap();
        Some(Message::Picture { page, at_ns, planes })
    }

    #[test]
    fn a_picture_is_said_when_it_is_another_one() {
        let (news, now) = (News::default(), Instant::now());
        assert_eq!(next(&news), None);
        draw(&news, Page::Post, 1, &BLACK, now);
        assert_eq!(next(&news), picture(Page::Post, 1, &BLACK));
        draw(&news, Page::Post, 2, &BLACK, now);
        assert_eq!(next(&news), None);
        // Only the last one, when nobody took those before.
        draw(&news, Page::Post, 3, &WHITE, now);
        draw(&news, Page::Post, 4, &BLACK, now);
        draw(&news, Page::Pre, 5, &WHITE, now);
        assert_eq!(next(&news), picture(Page::Pre, 5, &WHITE));
        assert_eq!(next(&news), picture(Page::Post, 4, &BLACK));
        assert_eq!(next(&news), None);
    }

    #[test]
    fn somebody_new_hears_first_how_both_look() {
        let (news, now) = (News::default(), Instant::now());
        draw(&news, Page::Pre, 1, &BLACK, now);
        draw(&news, Page::Post, 2, &WHITE, now);
        while next(&news).is_some() {}
        news.play(Page::Pre, 3, &[[0.5; 2]]);
        news.begin();
        assert_eq!(next(&news), picture(Page::Pre, 1, &BLACK));
        assert_eq!(next(&news), picture(Page::Post, 2, &WHITE));
        assert_eq!(next(&news), None, "the sound of before is over");
    }

    #[test]
    fn a_page_works_while_it_is_drawn() {
        let (news, now) = (News::default(), Instant::now());
        assert_eq!(news.work(now), [false, false]);
        draw(&news, Page::Pre, 1, &BLACK, now);
        assert_eq!(news.work(now), [true, false]);
        let later = now + DRAWN;
        assert_eq!(news.work(later - Duration::from_millis(1)), [true, false]);
        assert_eq!(news.work(later), [false, false]);
        // The same picture again shows that it is still there.
        draw(&news, Page::Pre, 2, &BLACK, later);
        draw(&news, Page::Post, 2, &BLACK, later);
        assert_eq!(news.work(later), [true, true]);
    }

    #[test]
    fn sound_goes_first_and_the_oldest_is_left_out() {
        let news = News::default();
        draw(&news, Page::Pre, 1, &BLACK, Instant::now());
        for n in 0..=WAIT as i64 {
            news.play(Page::Post, n, &[[0.25, n as f32]]);
        }
        for n in 1..=WAIT as i64 {
            let sound = Message::Sound { page: Page::Post, at_ns: n, frames: vec![[0.25, n as f32]] };
            assert_eq!(next(&news), Some(sound));
        }
        assert_eq!(next(&news), picture(Page::Pre, 1, &BLACK));
    }

    #[test]
    fn a_picture_of_another_size_is_refused() {
        let (news, now) = (News::default(), Instant::now());
        let size = Size::new(SIZE.0, SIZE.1).unwrap();
        assert_eq!(news.draw(Page::Pre, 1, size, &BLACK[4..], now), Err(Error::WrongPlanes(size)));
        assert_eq!((next(&news), news.work(now)), (None, [false, false]));
    }
}
