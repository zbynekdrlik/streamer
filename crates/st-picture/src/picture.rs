//! The pictures that come in, and the one that goes out.

/// Why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a picture of {0} x {1} cannot be made larger: it is empty, or its width is odd")]
    UnusableSize(usize, usize),
    #[error("the planes are neither those of 4:2:2 nor of 4:2:0 in {} x {}", .0.width, .0.height)]
    WrongPlanes(Size),
    #[error("two thirds and a sixth of {} x {} are no sizes", .0.width, .0.height)]
    NoPage(Size),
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

    /// How many samples each plane of the colour has in 4:2:2.
    pub(crate) fn coloured(self) -> usize {
        self.width / 2 * self.height
    }
}

/// A source's picture in 8 bits. Its planes have no gaps between the rows.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    size: Size,
    planes: [&'a [u8]; 3],
    is_halved: bool,
}

impl<'a> Picture<'a> {
    /// `u` and `v` have half the width of `y`. They have as many rows (4:2:2) or half of them (4:2:0); their length
    /// says which.
    pub fn new(size: Size, y: &'a [u8], u: &'a [u8], v: &'a [u8]) -> Result<Self, Error> {
        let whole = size.coloured();
        let is_halved = u.len() != whole;
        let fits = !is_halved || (size.height.is_multiple_of(2) && u.len() == whole / 2);
        if y.len() != size.bright() || !fits || v.len() != u.len() {
            return Err(Error::WrongPlanes(size));
        }
        Ok(Self { size, planes: [y, u, v], is_halved })
    }

    /// One in 4:2:2 whose planes lie one after the other.
    pub fn in_one(size: Size, planes: &'a [u8]) -> Result<Self, Error> {
        let (y, rest) = planes.split_at_checked(size.bright()).ok_or(Error::WrongPlanes(size))?;
        let (u, v) = rest.split_at_checked(size.coloured()).ok_or(Error::WrongPlanes(size))?;
        Self::new(size, y, u, v)
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Y, U and V.
    pub fn planes(&self) -> [&'a [u8]; 3] {
        self.planes
    }

    /// Whether the colour has only every second row (4:2:0).
    pub fn is_halved(&self) -> bool {
        self.is_halved
    }

    /// Whether it is of the size that is drawn.
    pub(crate) fn fits(&self, size: Size) -> Result<(), Error> {
        if self.size == size { Ok(()) } else { Err(Error::OtherSize(self.size, size)) }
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
        let of = |height, y, u, v| {
            let size = Size::new(4, height).unwrap();
            let picture = Picture::new(size, &[0; 99][..y], &[0; 99][..u], &[0; 99][..v]);
            picture
                .map(|picture| (picture.size() == size, picture.is_halved()))
                .map_err(|e| e == Error::WrongPlanes(size))
        };
        assert_eq!(of(4, 16, 8, 8), Ok((true, false)));
        assert_eq!(of(4, 16, 4, 4), Ok((true, true)));
        assert_eq!(of(3, 12, 6, 6), Ok((true, false)));
        // Of three rows there is no half.
        for (height, y, u, v) in [
            (4, 15, 8, 8),
            (4, 16, 7, 8),
            (4, 16, 8, 7),
            (4, 16, 4, 8),
            (4, 16, 8, 4),
            (4, 16, 5, 5),
            (3, 12, 3, 3),
        ] {
            assert_eq!(of(height, y, u, v), Err(true), "{height}: {y}, {u}, {v}");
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

    #[test]
    fn planes_can_lie_one_after_the_other() {
        let (size, bytes) = (Size::new(4, 2).unwrap(), std::array::from_fn::<u8, 17, _>(|n| n as u8));
        let planes = Picture::in_one(size, &bytes[..16]).unwrap().planes();
        assert_eq!(planes, [&bytes[..8], &bytes[8..12], &bytes[12..16]]);
        for wrong in [0, 7, 11, 12, 14, 15, 17] {
            assert_eq!(
                Picture::in_one(size, &bytes[..wrong]).err(),
                Some(Error::WrongPlanes(size)),
                "{wrong}"
            );
        }
    }
}
