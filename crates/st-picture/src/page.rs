//! The small picture for the page of the operator: the preview, and below it all four sources side by side. What goes out
//! is not in it, the page has that as it comes back.
//!
//! The preview is two thirds as wide and as high as the sources, so three old samples in a row give two new ones: the
//! first is made of the first and half of the second, the other one of the rest. The four are a sixth as wide and as high,
//! and each new sample is the mean of six by six old ones. That is as much as each new pixel covers.

use crate::{Error, Picture, Size};

/// All of them, in 4:2:0 and 8 bits.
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

    /// The size of all together.
    pub fn size(sources: Size) -> Result<Size, Error> {
        let (width, height) = (sources.width(), sources.height());
        if !width.is_multiple_of(12) || !height.is_multiple_of(12) {
            return Err(Error::NoPage(sources));
        }
        Size::new(width / 3 * 2, height / 6 * 5)
    }

    /// The brightness, row by row.
    pub fn y(&self) -> &[u8] {
        &self.y
    }

    /// The colour, row by row, U and V in turns. It has half the rows of the brightness.
    pub fn uv(&self) -> &[u8] {
        &self.uv
    }

    /// Draws the four sources, and the one with this number large.
    ///
    /// # Panics
    ///
    /// When it is a fifth one.
    pub fn draw(&mut self, sources: &[Picture; 4], preview: usize) -> Result<(), Error> {
        for source in sources {
            source.fits(self.sources)?;
        }
        let (width, height) = (self.sources.width() / 3 * 2, self.sources.height() / 3 * 2);
        for (n, new) in self.y.iter_mut().enumerate() {
            *new = sample(sources, preview, 0, (n % width, n / width), (width, height));
        }
        for (n, new) in self.uv.iter_mut().enumerate() {
            let at = (n % width / 2, n / width);
            *new = sample(sources, preview, 1 + n % 2, at, (width / 2, height / 2));
        }
        Ok(())
    }
}

/// The new sample of a plane. `large` is the size of the preview in it.
fn sample(
    sources: &[Picture; 4],
    preview: usize,
    plane: usize,
    (x, y): (usize, usize),
    large: (usize, usize),
) -> u8 {
    if y < large.1 {
        return ((ninefold(&sources[preview], plane, x, y) + 4) / 9) as u8;
    }
    let width = large.0 / 4;
    mean(&sources[x / width], plane, x % width, y - large.1)
}

/// Nine times the new sample.
fn ninefold(picture: &Picture, plane: usize, x: usize, y: usize) -> u32 {
    let columns = thirds(x);
    // The colour of a picture in 4:2:2 has a row for each of the brightness, so three of them give one.
    let rows = match is_whole(picture, plane) {
        false => thirds(y),
        true => [(3 * y, 1), (3 * y + 1, 1), (3 * y + 2, 1)],
    };
    let row = |(row, down): (usize, u32)| -> u32 {
        let old = row_of(picture, plane, row);
        columns.iter().map(|(column, across)| u32::from(old[*column]) * across * down).sum()
    };
    rows.into_iter().map(row).sum()
}

/// The old samples of a new one in one direction, with their weights. These are 3 together.
fn thirds(new: usize) -> [(usize, u32); 3] {
    let old = new / 2 * 3;
    let weights = if new.is_multiple_of(2) { [2, 1, 0] } else { [0, 1, 2] };
    [(old, weights[0]), (old + 1, weights[1]), (old + 2, weights[2])]
}

/// Of the six columns that a new sample covers, and of as many rows, or twice as many.
fn mean(picture: &Picture, plane: usize, x: usize, y: usize) -> u8 {
    let rows = if is_whole(picture, plane) { 12 } else { 6 };
    let row = |row| row_of(picture, plane, row)[6 * x..][..6].iter().map(|old| u32::from(*old)).sum::<u32>();
    let sum: u32 = (rows * y..rows * (y + 1)).map(row).sum();
    let all = 6 * rows as u32;
    ((sum + all / 2) / all) as u8
}

/// Whether it is a plane of the colour with as many rows as the brightness (4:2:2).
fn is_whole(picture: &Picture, plane: usize) -> bool {
    plane > 0 && !picture.is_halved()
}

fn row_of<'a>(picture: &Picture<'a>, plane: usize, row: usize) -> &'a [u8] {
    let width = if plane == 0 { picture.size().width() } else { picture.size().width() / 2 };
    &picture.planes()[plane][row * width..][..width]
}
