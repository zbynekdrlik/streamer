//! The picture of the processor against the filter's formula, and against what everybody can see.

use std::f64::consts::PI;

use st_picture::{Error, Picture, Plan, Program, Share, Size, cpu};

/// How far a sample may be from the formula. Half of one is the rounding, the rest are the weights.
const NEAR: f64 = 0.65;

/// A picture with planes of its own.
struct Frame {
    size: Size,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Frame {
    /// Each sample from its plane, column and row.
    fn new(width: usize, height: usize, sample: impl Fn(usize, usize, usize) -> u8) -> Self {
        let plane = |plane, width| (0..width * height).map(|n| sample(plane, n % width, n / width)).collect();
        let (y, u, v) = (plane(0, width), plane(1, width / 2), plane(2, width / 2));
        Self { size: Size::new(width, height).unwrap(), y, u, v }
    }

    /// Samples without any order, always the same ones for a `seed`.
    fn noise(width: usize, height: usize, seed: usize) -> Self {
        Self::new(width, height, |plane, x, y| {
            let mut n = (seed * 31 + plane * 7919 + x * 104_729 + y * 1_299_709 + 1) as u32;
            for _ in 0..3 {
                n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
            }
            (n >> 24) as u8
        })
    }

    /// The same in 4:2:0, with the first half of the rows of colour.
    fn halved(mut self) -> Self {
        let half = self.u.len() / 2;
        self.u.truncate(half);
        self.v.truncate(half);
        self
    }

    fn picture(&self) -> Picture<'_> {
        Picture::new(self.size, &self.y, &self.u, &self.v).unwrap()
    }
}

fn drawn(first: &Frame, fade: Option<(&Frame, Share)>) -> Program {
    let mut program = Program::of(first.size);
    let fade = fade.map(|(second, share)| (second.picture(), share));
    cpu::draw(&Plan { first: first.picture(), fade }, &mut program).unwrap();
    program
}

/// The filter at any distance from an old sample.
fn lanczos(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        return 1.0;
    }
    if x.abs() >= 3.0 {
        return 0.0;
    }
    3.0 * (x * PI).sin() * (x * PI / 3.0).sin() / (x * PI).powi(2)
}

/// A plane at a place between its samples. The ends go on.
fn at(plane: &[u8], width: usize, (x, y): (f64, f64)) -> f64 {
    let height = plane.len() / width;
    let near = |place: f64| (place.floor() as i64 - 3)..=(place.floor() as i64 + 4);
    let (mut sum, mut weights) = (0.0, 0.0);
    for row in near(y) {
        for column in near(x) {
            let weight = lanczos(row as f64 - y) * lanczos(column as f64 - x);
            let row = row.clamp(0, height as i64 - 1) as usize;
            let column = column.clamp(0, width as i64 - 1) as usize;
            sum += weight * f64::from(plane[row * width + column]);
            weights += weight;
        }
    }
    (sum / weights).clamp(0.0, 255.0)
}

#[test]
fn it_is_the_filter_in_both_directions() {
    let frame = Frame::noise(48, 28, 1);
    let program = drawn(&frame, None);
    for (n, y) in program.y().iter().enumerate() {
        let (column, row) = (n % 96, n / 96);
        // From the middles of the new pixels to the middles of the old ones.
        let place = |new: usize| (new as f64 + 0.5) / 2.0 - 0.5;
        let exact = at(&frame.y, 48, (place(column), place(row)));
        assert!((f64::from(*y) - exact).abs() < NEAR, "{column}, {row}: {y} and {exact}");
    }
    for (n, both) in program.uv().as_chunks::<2>().0.iter().enumerate() {
        let (column, row) = (n % 48, n / 48);
        // The colour stands at the first of its two pixels: new pixel 2n, whose middle is at n + 0.25 old ones.
        let bright = (2.0 * column as f64 + 0.5) / 2.0 - 0.5;
        for (sample, plane) in both.iter().zip([&frame.u, &frame.v]) {
            let exact = at(plane, 24, (bright / 2.0, row as f64));
            assert!((f64::from(*sample) - exact).abs() < NEAR, "{column}, {row}: {sample} and {exact}");
        }
    }
}

#[test]
fn the_rows_of_colour_that_are_missing_are_made_first() {
    let halved = Frame::noise(48, 28, 5).halved();
    // A row of colour stands between the rows 2n and 2n + 1 of the brightness.
    let rows = |plane: &[u8]| -> Vec<u8> {
        let exact = (0..28 * 24).map(|n| at(plane, 24, ((n % 24) as f64, ((n / 24) as f64 - 0.5) / 2.0)));
        exact.map(|sample| sample.round() as u8).collect()
    };
    let whole = Frame { size: halved.size, y: halved.y.clone(), u: rows(&halved.u), v: rows(&halved.v) };
    let (program, exact) = (drawn(&halved, None), drawn(&whole, None));
    assert_eq!(program.y(), exact.y());
    // Now and then the two round a sample to different sides.
    assert!(program.uv().iter().zip(exact.uv()).all(|(a, b)| a.abs_diff(*b) <= 2));
    let same = program.uv().iter().zip(exact.uv()).filter(|(a, b)| a == b).count();
    assert!(same * 10 > program.uv().len() * 9, "{same} of {}", program.uv().len());
}

/// The shader is held against these pictures too. Whoever changes a byte changes it there as well.
#[test]
fn the_bytes_are_agreed() {
    let (whole, halved) = (Frame::noise(48, 28, 1), Frame::noise(48, 28, 5).halved());
    let sum = |program: &Program| {
        let bytes = program.y().iter().chain(program.uv());
        let sum = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
        });
        format!("{sum:016x}")
    };
    assert_eq!(sum(&drawn(&whole, None)), "1e9c4cb56592ad25");
    assert_eq!(sum(&drawn(&halved, None)), "3cdf60d15a5bd843");
    assert_eq!(sum(&drawn(&whole, Some((&halved, Share::of(7, 60))))), "2325f01a5c8b9f71");
}

#[test]
fn an_even_picture_stays_as_it_is() {
    for value in 0..=255 {
        let frame = || Frame::new(4, 4, |plane, _, _| value ^ [0, 85, 170][plane]);
        for program in [drawn(&frame(), None), drawn(&frame().halved(), None)] {
            assert!(program.y().iter().all(|y| *y == value));
            assert!(program.uv().chunks(2).all(|uv| uv == [value ^ 85, value ^ 170]), "U before V");
        }
    }
}

#[test]
fn an_edge_stays_where_it_was() {
    let frame = Frame::new(32, 2, |plane, x, _| if x < [16, 8, 8][plane] { 40 } else { 200 });
    let program = drawn(&frame, None);
    let y = &program.y()[..64];
    assert!(y[31] < 120 && y[32] > 120, "{y:?}");
    assert_eq!(u16::from(y[31]) + u16::from(y[32]), 240, "the edge is in the middle between two pixels");
    // The first pixel after the edge has the new colour, and the colour between belongs to the pixels before it.
    let u: Vec<u8> = program.uv()[..64].iter().copied().step_by(2).collect();
    assert!(u[14] < 60 && u[16] > 180, "{u:?}");
}

#[test]
fn a_sharp_edge_does_not_go_round_from_black_to_white() {
    // The filter goes beyond black and beyond white beside such an edge, in both directions.
    let across = drawn(&Frame::new(16, 16, |_, x, _| if x < 8 { 0 } else { 255 }), None);
    assert!(
        across
            .y()
            .chunks(32)
            .all(|row| row[..16].iter().all(|y| *y < 60) && row[16..].iter().all(|y| *y > 195))
    );
    let down = drawn(&Frame::new(16, 16, |_, _, y| if y < 8 { 0 } else { 255 }), None);
    assert!(down.y()[..16 * 32].iter().all(|y| *y < 60) && down.y()[16 * 32..].iter().all(|y| *y > 195));
    let colour = drawn(&Frame::new(32, 2, |_, x, _| if x < 8 { 0 } else { 255 }), None);
    assert!(
        colour
            .uv()
            .chunks(64)
            .all(|row| row[..30].iter().all(|uv| *uv < 60) && row[32..].iter().all(|uv| *uv > 195))
    );
}

#[test]
fn a_fade_goes_from_one_picture_to_the_other() {
    let (first, second) = (Frame::noise(16, 6, 2), Frame::noise(16, 6, 3));
    let (alone, other) = (drawn(&first, None), drawn(&second, None));
    assert_ne!(alone, other);
    let faded = |part| drawn(&first, Some((&second, Share::of(part, 60))));
    assert_eq!(faded(0), alone);
    assert_eq!(faded(60), other);
    // The fade first, the filter after it.
    let quarter = |first: &[u8], second: &[u8]| -> Vec<u8> {
        first.iter().zip(second).map(|(a, b)| ((3 * u32::from(*a) + u32::from(*b) + 2) / 4) as u8).collect()
    };
    let (y, u, v) =
        (quarter(&first.y, &second.y), quarter(&first.u, &second.u), quarter(&first.v, &second.v));
    assert_eq!(faded(15), drawn(&Frame { size: first.size, y, u, v }, None));
}

#[test]
fn pictures_of_another_size_are_refused() {
    let (frame, other) = (Frame::noise(8, 4, 4), Frame::noise(8, 6, 4));
    let mut program = Program::of(frame.size);
    let refused = Err(Error::OtherSize(other.size, frame.size));
    let alone = Plan { first: other.picture(), fade: None };
    assert_eq!(cpu::draw(&alone, &mut program), refused);
    let fade = Plan { first: frame.picture(), fade: Some((other.picture(), Share::of(1, 2))) };
    assert_eq!(cpu::draw(&fade, &mut program), refused);
    assert_eq!(program, Program::of(frame.size), "nothing was drawn");
}
