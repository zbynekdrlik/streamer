//! The small picture for the page against the part of the old pixels that each new one covers.

mod common;

use common::Frame;
use st_picture::{Error, Page, Plan, Share, Size};

fn drawn(first: &Frame, fade: Option<(&Frame, Share)>, preview: &Frame) -> Page {
    let mut page = Page::of(first.size).unwrap();
    let fade = fade.map(|(second, share)| (second.picture(), share));
    page.draw(&Plan { first: first.picture(), fade }, &preview.picture()).unwrap();
    page
}

/// The upper or the lower half of a page: Y, U and V.
fn half(page: &Page, lower: usize) -> [Vec<u8>; 3] {
    let part = |plane: &[u8]| plane.chunks(plane.len() / 2).nth(lower).unwrap().to_vec();
    let (y, uv) = (part(page.y()), part(page.uv()));
    let of = |first: usize| uv.iter().copied().skip(first).step_by(2).collect();
    [y, of(0), of(1)]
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

fn is_what_it_covers([y, u, v]: [Vec<u8>; 3], frame: &Frame) {
    let (width, height) = (frame.size.width(), frame.size.height());
    let down = if frame.picture().is_halved() { 1.5 } else { 3.0 };
    let size = [(width / 3 * 2, height / 3 * 2), (width / 3, height / 3), (width / 3, height / 3)];
    let old = [(&frame.y, width, 1.5), (&frame.u, width / 2, down), (&frame.v, width / 2, down)];
    for ((new, (width, height)), (old, old_width, down)) in [y, u, v].iter().zip(size).zip(old) {
        assert_eq!(new.len(), width * height);
        for (n, new) in new.iter().enumerate() {
            let (x, y) = (n % width, n / width);
            let exact = covered(old, old_width, (x, y), (1.5, down));
            assert!((f64::from(*new) - exact).abs() < 0.5001, "{x}, {y}: {new} and {exact}");
        }
    }
}

#[test]
fn each_pixel_is_what_it_covers() {
    let (whole, halved) = (Frame::noise(24, 18, 1), Frame::noise(24, 18, 5).halved());
    let page = drawn(&whole, None, &halved);
    is_what_it_covers(half(&page, 0), &whole);
    is_what_it_covers(half(&page, 1), &halved);
    let page = drawn(&halved, None, &whole);
    is_what_it_covers(half(&page, 0), &halved);
    is_what_it_covers(half(&page, 1), &whole);
}

#[test]
fn only_what_goes_out_fades() {
    let (first, second, preview) =
        (Frame::noise(12, 12, 2), Frame::noise(12, 12, 3).halved(), Frame::noise(12, 12, 4));
    let faded = |part| drawn(&first, Some((&second, Share::of(part, 60))), &preview);
    let (alone, other) = (drawn(&first, None, &preview), drawn(&second, None, &preview));
    assert_eq!(faded(0), alone);
    assert_eq!(faded(60), other);
    let quarter = faded(15);
    assert_eq!(half(&quarter, 1), half(&alone, 1));
    let planes = half(&alone, 0).into_iter().zip(half(&other, 0)).zip(half(&quarter, 0));
    for ((first, second), new) in planes {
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
        let frame = || Frame::new(6, 6, |plane, _, _| value ^ [0, 85, 170][plane]);
        let page = drawn(&frame(), Some((&frame().halved(), Share::of(1, 3))), &frame());
        assert!(page.y().iter().all(|y| *y == value));
        assert!(page.uv().chunks(2).all(|uv| uv == [value ^ 85, value ^ 170]), "U before V");
    }
}

#[test]
fn what_does_not_fit_is_refused() {
    assert_eq!(Page::size(Size::new(1920, 1080).unwrap()), Size::new(1280, 1440));
    for (width, height) in [(8, 6), (12, 8), (10, 10)] {
        let size = Size::new(width, height).unwrap();
        assert_eq!(Page::of(size), Err(Error::NotInThirds(size)));
    }
    let (frame, other) = (Frame::noise(6, 6, 1), Frame::noise(6, 12, 1));
    let empty = Page::of(frame.size).unwrap();
    let mut page = empty.clone();
    let mut draw = |first: &Frame, second: &Frame, preview: &Frame| {
        let fade = Some((second.picture(), Share::of(1, 2)));
        page.draw(&Plan { first: first.picture(), fade }, &preview.picture())
    };
    let refused = Err(Error::OtherSize(other.size, frame.size));
    assert_eq!(draw(&other, &frame, &frame), refused);
    assert_eq!(draw(&frame, &other, &frame), refused);
    assert_eq!(draw(&frame, &frame, &other), refused);
    assert_eq!(page, empty, "nothing was drawn");
}
