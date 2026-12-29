//! The small picture for the page against the part of the old pixels that each new one covers.

mod common;

use common::Frame;
use st_picture::{Error, Page, Seen, Share, Size};

fn drawn(sources: &[Frame; 4], seen: Seen) -> Page {
    let mut page = Page::of(sources[0].size).unwrap();
    page.draw(&sources.each_ref().map(Frame::picture), &seen).unwrap();
    page
}

/// A part of the page.
#[derive(Clone, Copy)]
enum Part {
    Program,
    Preview,
    Small(usize),
}

/// Y, U and V of a part, and how wide it is in each.
fn part(page: &Page, sources: Size, part: Part) -> [(Vec<u8>, usize); 3] {
    let (width, height) = (sources.width(), sources.height());
    let of = |plane: &[u8], stride: usize, samples: usize, halves: usize| {
        let (left, top, across, down) = match part {
            Part::Program => (0, 0, width / 3 * 2, height / 3 * 2),
            Part::Preview => (0, height / 3 * 2, width / 3 * 2, height / 3 * 2),
            Part::Small(n) => (width / 6 * n, height / 3 * 4, width / 6, height / 6),
        };
        let [left, top, across, down] = [left, top, across, down].map(|it| it / halves);
        let row = |row: usize| plane[(top + row) * stride..][left * samples..][..across * samples].to_vec();
        ((0..down).flat_map(row).collect::<Vec<_>>(), across)
    };
    let (y, (uv, across)) = (of(page.y(), width / 3 * 2, 1, 1), of(page.uv(), width / 3 * 2, 2, 2));
    let every_second = |first: usize| uv.iter().copied().skip(first).step_by(2).collect();
    [y, (every_second(0), across), (every_second(1), across)]
}

/// What a new pixel sees of a plane when each is as large as so many old ones.
fn covered(plane: &[u8], width: usize, (x, y): (usize, usize), (across, down): (f64, f64)) -> f64 {
    let part = |old: usize, new: usize, large: f64| {
        let (from, to) = (new as f64 * large, (new + 1) as f64 * large);
        (to.min((old + 1) as f64) - from.max(old as f64)).max(0.0) / large
    };
    let samples = plane.iter().enumerate();
    samples.map(|(n, old)| f64::from(*old) * part(n % width, x, across) * part(n / width, y, down)).sum()
}

/// `large` is how many old samples a new one covers in each direction.
fn is_what_it_covers(new: [(Vec<u8>, usize); 3], frame: &Frame, large: f64) {
    let width = frame.size.width();
    let down = if frame.picture().is_halved() { large } else { 2.0 * large };
    let old = [(&frame.y, width, large), (&frame.u, width / 2, down), (&frame.v, width / 2, down)];
    for ((new, across), (old, old_width, down)) in new.iter().zip(old) {
        assert_eq!(new.len() as f64, old.len() as f64 / large / down);
        for (n, new) in new.iter().enumerate() {
            let (x, y) = (n % across, n / across);
            let exact = covered(old, old_width, (x, y), (large, down));
            assert!((f64::from(*new) - exact).abs() < 0.5001, "{x}, {y}: {new} and {exact}");
        }
    }
}

fn noise(seed: usize) -> [Frame; 4] {
    [0, 1, 2, 3].map(|n| {
        let frame = Frame::noise(36, 24, seed + n);
        if n % 2 == 0 { frame } else { frame.halved() }
    })
}

#[test]
fn each_pixel_is_what_it_covers() {
    let sources = noise(1);
    for (first, preview) in [(0, 1), (1, 0), (2, 3), (3, 3)] {
        let page = drawn(&sources, Seen { first, fade: None, preview });
        let part = |of| part(&page, sources[0].size, of);
        is_what_it_covers(part(Part::Program), &sources[first], 1.5);
        is_what_it_covers(part(Part::Preview), &sources[preview], 1.5);
        for (n, source) in sources.iter().enumerate() {
            is_what_it_covers(part(Part::Small(n)), source, 6.0);
        }
    }
}

#[test]
fn only_what_goes_out_fades() {
    let sources = noise(2);
    let page = |first, fade| drawn(&sources, Seen { first, fade, preview: 2 });
    let faded = |part| page(0, Some((1, Share::of(part, 60))));
    let (alone, other) = (page(0, None), page(1, None));
    assert_eq!(faded(0), alone);
    assert_eq!(faded(60), other);
    let quarter = faded(15);
    let size = sources[0].size;
    for still in [Part::Preview, Part::Small(0), Part::Small(1), Part::Small(3)] {
        assert_eq!(part(&quarter, size, still), part(&alone, size, still));
    }
    let planes = part(&alone, size, Part::Program).into_iter().zip(part(&other, size, Part::Program));
    for (((first, _), (second, _)), (new, _)) in planes.zip(part(&quarter, size, Part::Program)) {
        for ((first, second), new) in first.iter().zip(second).zip(new) {
            let exact = f64::from(*first) * 0.75 + f64::from(second) * 0.25;
            // Both were rounded already.
            assert!((f64::from(new) - exact).abs() <= 1.0, "{new} and {exact}");
        }
    }
}

#[test]
fn an_even_picture_stays_as_it_is() {
    for value in [0, 1, 128, 254, 255] {
        let frame = || Frame::new(12, 12, |plane, _, _| value ^ [0, 85, 170][plane]);
        let sources = [frame(), frame().halved(), frame(), frame().halved()];
        let page = drawn(&sources, Seen { first: 0, fade: Some((1, Share::of(1, 3))), preview: 2 });
        assert!(page.y().iter().all(|y| *y == value));
        assert!(page.uv().chunks(2).all(|uv| uv == [value ^ 85, value ^ 170]), "U before V");
    }
}

#[test]
fn what_does_not_fit_is_refused() {
    assert_eq!(Page::size(Size::new(1920, 1080).unwrap()), Size::new(1280, 1620));
    for (width, height) in [(18, 12), (12, 18), (12, 6), (6, 12)] {
        let size = Size::new(width, height).unwrap();
        assert_eq!(Page::of(size), Err(Error::NoPage(size)));
    }
    let (frame, other) = (Frame::noise(12, 12, 1), Frame::noise(12, 24, 1));
    let empty = Page::of(frame.size).unwrap();
    for wrong in 0..4 {
        let mut page = empty.clone();
        let sources = [0, 1, 2, 3].map(|n| if n == wrong { other.picture() } else { frame.picture() });
        let done = page.draw(&sources, &Seen { first: 0, fade: None, preview: 1 });
        assert_eq!(done, Err(Error::OtherSize(other.size, frame.size)));
        assert_eq!(page, empty, "nothing was drawn");
    }
}
