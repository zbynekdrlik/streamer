//! The small picture for the page of the operator: what goes out, and below it the preview.
//!
//! Each is two thirds as wide and as high as the sources, so three old samples in a row give two new ones: the first is
//! made of the first and half of the second, the other one of the rest. That is as much as each new pixel covers.

use crate::{Error, Picture, Plan, Size};

/// Both pictures, one above the other, in 4:2:0 and 8 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    sources: Size,
    y: Vec<u8>,
    uv: Vec<u8>,
}

impl Page {
    /// For sources of this size. It is not black, it is only room for a picture.
    pub fn of(sources: Size) -> Result<Self, Error> {
        let size = Self::size(sources)?;
        Ok(Self { sources, y: vec![0; size.bright()], uv: vec![0; size.coloured()] })
    }

    /// The size of both together.
    pub fn size(sources: Size) -> Result<Size, Error> {
        let (width, height) = (sources.width(), sources.height());
        if !width.is_multiple_of(6) || !height.is_multiple_of(6) {
            return Err(Error::NotInThirds(sources));
        }
        Size::new(width / 3 * 2, height / 3 * 4)
    }

    /// The brightness, row by row.
    pub fn y(&self) -> &[u8] {
        &self.y
    }

    /// The colour, row by row, U and V in turns. It has half the rows of the brightness.
    pub fn uv(&self) -> &[u8] {
        &self.uv
    }

    /// Draws what the plan says, and below it the preview.
    pub fn draw(&mut self, plan: &Plan, preview: &Picture) -> Result<(), Error> {
        plan.fits(self.sources)?;
        preview.fits(self.sources)?;
        let below = Plan { first: *preview, fade: None };
        let (bright, coloured) = (self.y.len() / 2, self.uv.len() / 2);
        let halves = self.y.chunks_exact_mut(bright).zip(self.uv.chunks_exact_mut(coloured));
        for (plan, (y, uv)) in [plan, &below].into_iter().zip(halves) {
            let width = self.sources.width() / 3 * 2;
            for (n, new) in y.iter_mut().enumerate() {
                *new = seen(plan, 0, n % width, n / width);
            }
            for (n, new) in uv.iter_mut().enumerate() {
                *new = seen(plan, 1 + n % 2, n % width / 2, n / width);
            }
        }
        Ok(())
    }
}

/// The new sample of a plane. It is rounded once, after the fade.
fn seen(plan: &Plan, plane: usize, x: usize, y: usize) -> u8 {
    let first = ninefold(&plan.first, plane, x, y);
    match &plan.fade {
        None => ((first + 4) / 9) as u8,
        Some((second, share)) => share.mix_ninefold(first, ninefold(second, plane, x, y)),
    }
}

/// Nine times the new sample.
fn ninefold(picture: &Picture, plane: usize, x: usize, y: usize) -> u32 {
    let columns = thirds(x);
    // The colour of a picture in 4:2:2 has a row for each of the brightness, so three of them give one.
    let rows = match (plane, picture.is_halved()) {
        (0, _) | (_, true) => thirds(y),
        _ => [(3 * y, 1), (3 * y + 1, 1), (3 * y + 2, 1)],
    };
    let width = if plane == 0 { picture.size().width() } else { picture.size().width() / 2 };
    let old = picture.planes()[plane];
    let row = |(row, down): (usize, u32)| -> u32 {
        columns.iter().map(|(column, across)| u32::from(old[row * width + column]) * across * down).sum()
    };
    rows.into_iter().map(row).sum()
}

/// The old samples of a new one in one direction, with their weights. These are 3 together.
fn thirds(new: usize) -> [(usize, u32); 3] {
    let old = new / 2 * 3;
    let weights = if new.is_multiple_of(2) { [2, 1, 0] } else { [0, 1, 2] };
    [(old, weights[0]), (old + 1, weights[1]), (old + 2, weights[2])]
}
