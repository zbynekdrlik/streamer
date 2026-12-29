//! The picture as the processor makes it. It is much too slow for a broadcast in 4K; it says what is right.

use crate::lanczos::{BRIGHT, COLOURED, WHOLE, around};
use crate::{Error, Picture, Plan, Program, Size};

/// Draws the picture of a plan.
pub fn draw(plan: &Plan, program: &mut Program) -> Result<(), Error> {
    let size = program.sources();
    let fits = |picture: &Picture| match picture.size() {
        same if same == size => Ok(()),
        other => Err(Error::OtherSize(other, size)),
    };
    fits(&plan.first)?;
    if let Some((second, _)) = &plan.fade {
        fits(second)?;
    }
    let [y, u, v] = [0, 1, 2].map(|plane| seen(plan, plane));
    enlarge(&y, size, &mut program.y);
    widen(&u, size, &mut program.uv, 0);
    widen(&v, size, &mut program.uv, 1);
    Ok(())
}

/// What is seen of a plane, in the size of the sources and in 4:2:2.
fn seen(plan: &Plan, plane: usize) -> Vec<u8> {
    let first = whole(&plan.first, plane);
    match &plan.fade {
        None => first,
        Some((second, share)) => {
            let both = first.into_iter().zip(whole(second, plane));
            both.map(|(first, second)| share.mix(first, second)).collect()
        }
    }
}

/// A plane with all of its rows. In 4:2:0 a row of colour stands between two of the brightness, as the old samples of
/// the brightness stand between the new ones.
fn whole(picture: &Picture, plane: usize) -> Vec<u8> {
    let old = picture.planes()[plane];
    if plane == 0 || !picture.is_halved() {
        return old.to_vec();
    }
    let (width, height) = (picture.size().width() / 2, picture.size().height());
    let sample = |x: usize, y: usize| {
        let around = around(y, height / 2, &BRIGHT).into_iter();
        rounded(around.map(|(at, weight)| i32::from(old[at * width + x]) * weight).sum(), WHOLE)
    };
    (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| sample(x, y)).collect()
}

/// Makes the brightness twice as wide and twice as high. It is rounded once, at the end.
fn enlarge(old: &[u8], size: Size, new: &mut [u8]) {
    let (width, height) = (size.width(), size.height());
    let wide: Vec<i32> = old
        .chunks_exact(width)
        .flat_map(|row| {
            (0..2 * width).map(|x| {
                around(x, width, &BRIGHT).into_iter().map(|(at, weight)| i32::from(row[at]) * weight).sum()
            })
        })
        .collect();
    for (y, row) in new.chunks_exact_mut(2 * width).enumerate() {
        let rows = around(y, height, &BRIGHT);
        for (x, new) in row.iter_mut().enumerate() {
            let sum = rows.iter().map(|(at, weight)| wide[at * 2 * width + x] * weight).sum();
            *new = rounded(sum, WHOLE * WHOLE);
        }
    }
}

/// Makes a plane of the colour twice as wide. It goes to every second place, from `first` on.
fn widen(old: &[u8], size: Size, new: &mut [u8], first: usize) {
    let width = size.width() / 2;
    for (old, new) in old.chunks_exact(width).zip(new.chunks_exact_mut(4 * width)) {
        for (x, new) in new.iter_mut().skip(first).step_by(2).enumerate() {
            let sum =
                around(x, width, &COLOURED).into_iter().map(|(at, weight)| i32::from(old[at]) * weight).sum();
            *new = rounded(sum, WHOLE);
        }
    }
}

/// The nearest sample to a sum whose weights are `whole` together. The filter can go beyond black and white.
fn rounded(sum: i32, whole: i32) -> u8 {
    (sum + whole / 2).div_euclid(whole).clamp(0, 255) as u8
}
