//! The pictures that come in, and the one that goes out.

/// Why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a picture of {0} x {1} cannot be made larger: it is empty, or its width is odd")]
    UnusableSize(usize, usize),
    #[error("the planes do not have the length of a picture of {} x {}", .0.width, .0.height)]
    WrongPlanes(Size),
    #[error("a picture of {} x {} does not go with one of {} x {}", .0.width, .0.height, .1.width, .1.height)]
    OtherSize(Size, Size),
}

/// The size of a source's picture in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    width: usize,
    height: usize,
}

impl Size {
    pub fn new(width: usize, height: usize) -> Result<Self, Error> {
        if width == 0 || height == 0 || !width.is_multiple_of(2) {
            return Err(Error::UnusableSize(width, height));
        }
        Ok(Self { width, height })
    }

    pub fn width(self) -> usize {
        self.width
    }

    pub fn height(self) -> usize {
        self.height
    }

    /// How many samples the plane of the brightness has.
    pub(crate) fn bright(self) -> usize {
        self.width * self.height
    }

    /// How many samples each plane of the colour has.
    pub(crate) fn coloured(self) -> usize {
        self.width / 2 * self.height
    }
}

/// A source's picture in 4:2:2, 8 bits. Its planes have no gaps between the rows.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    size: Size,
    pub(crate) planes: [&'a [u8]; 3],
}

impl<'a> Picture<'a> {
    /// `u` and `v` have half the width of `y`.
    pub fn new(size: Size, y: &'a [u8], u: &'a [u8], v: &'a [u8]) -> Result<Self, Error> {
        if y.len() != size.bright() || u.len() != size.coloured() || v.len() != size.coloured() {
            return Err(Error::WrongPlanes(size));
        }
        Ok(Self { size, planes: [y, u, v] })
    }

    pub fn size(&self) -> Size {
        self.size
    }
}

/// The picture for the encoder in 4:2:0, 8 bits, twice as wide and twice as high as the sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    size: Size,
    pub(crate) y: Vec<u8>,
    pub(crate) uv: Vec<u8>,
}

impl Program {
    /// For sources of this size. It is not black, it is only room for a picture.
    pub fn of(sources: Size) -> Self {
        Self { size: sources, y: vec![0; 4 * sources.bright()], uv: vec![0; 4 * sources.coloured()] }
    }

    /// The size of the sources it is made of.
    pub fn sources(&self) -> Size {
        self.size
    }

    /// The brightness, row by row.
    pub fn y(&self) -> &[u8] {
        &self.y
    }

    /// The colour, row by row, U and V in turns. It has half the rows of the brightness.
    pub fn uv(&self) -> &[u8] {
        &self.uv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_that_cannot_be_drawn_is_refused() {
        for (width, height) in [(0, 2), (2, 0), (3, 2)] {
            assert_eq!(Size::new(width, height), Err(Error::UnusableSize(width, height)));
        }
        let size = Size::new(4, 3).unwrap();
        assert_eq!((size.width(), size.height()), (4, 3));
    }

    #[test]
    fn planes_have_to_fit_the_size() {
        let size = Size::new(4, 3).unwrap();
        let of = |y, u, v| {
            Picture::new(size, &[0; 99][..y], &[0; 99][..u], &[0; 99][..v]).map(|picture| picture.size())
        };
        assert_eq!(of(12, 6, 6), Ok(size));
        for (y, u, v) in [(11, 6, 6), (12, 5, 6), (12, 6, 7)] {
            assert_eq!(of(y, u, v), Err(Error::WrongPlanes(size)));
        }
    }

    #[test]
    fn the_program_has_twice_the_width_and_the_height() {
        let size = Size::new(4, 3).unwrap();
        let program = Program::of(size);
        assert_eq!(program.sources(), size);
        assert_eq!(program.y().len(), 8 * 6);
        assert_eq!(program.uv().len(), 8 * 3, "four pairs in each of three rows");
    }
}
