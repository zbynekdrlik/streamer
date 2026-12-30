//! The picture in the size of the sources against what each sample is made of.

mod common;

use common::Frame;
use st_picture::{Error, Plain, Plan, Share, Size};

fn drawn(plan: &Plan) -> Plain {
    let mut plain = Plain::of(plan.first.size()).unwrap();
    plain.draw(plan).unwrap();
    plain
}

/// What a sample of the colour is made of: the mean of the two rows beside it, or the only one that there is.
fn exact(frame: &Frame, plane: usize, x: usize, row: usize) -> f64 {
    let width = frame.size.width() / 2;
    let old = |row: usize| f64::from([&frame.u, &frame.v][plane][row * width + x]);
    if frame.picture().is_halved() { old(row) } else { (old(2 * row) + old(2 * row + 1)) / 2.0 }
}

#[test]
fn each_sample_is_the_nearest_one() {
    let (width, height) = (36, 24);
    let frames = [Frame::noise(width, height, 1), Frame::noise(width, height, 2).halved()];
    for (first, second) in [(0, 1), (1, 0)] {
        let (first, second) = (&frames[first], &frames[second]);
        for part in [None, Some(0), Some(7), Some(59), Some(60)] {
            let share = part.map(|part| Share::of(part, 60));
            let fade = share.map(|share| (second.picture(), share));
            let plain = drawn(&Plan { first: first.picture(), fade });
            assert_eq!(plain.size(), first.size);
            let much = part.map_or(0.0, |part| part as f64 / 60.0);
            let is_near = |new: u8, one: f64, other: f64| {
                let exact = one * (1.0 - much) + other * much;
                assert!((f64::from(new) - exact).abs() < 0.51, "{part:?}: {new} and {exact}");
            };
            let (y, uv) = plain.bytes().split_at(width * height);
            assert_eq!(uv.len(), width * height / 2);
            for (new, (first, second)) in y.iter().zip(first.y.iter().zip(&second.y)) {
                is_near(*new, (*first).into(), (*second).into());
            }
            for (n, new) in uv.iter().enumerate() {
                let (x, row, plane) = (n % width / 2, n / width, n % 2);
                is_near(*new, exact(first, plane, x, row), exact(second, plane, x, row));
            }
        }
    }
}

#[test]
fn what_does_not_fit_is_refused() {
    let odd = Size::new(4, 3).unwrap();
    assert_eq!(Plain::of(odd), Err(Error::UnusableSize(4, 3)));
    let (small, large) = (Frame::noise(4, 2, 1), Frame::noise(4, 4, 1));
    let mut plain = Plain::of(small.size).unwrap();
    let error = Err(Error::OtherSize(large.size, small.size));
    assert_eq!(plain.draw(&Plan { first: large.picture(), fade: None }), error);
    let fade = Some((large.picture(), Share::of(1, 2)));
    assert_eq!(plain.draw(&Plan { first: small.picture(), fade }), error);
}
