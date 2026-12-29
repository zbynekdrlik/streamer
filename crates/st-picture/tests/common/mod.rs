use st_picture::{Picture, Size};

/// A picture with planes of its own.
pub struct Frame {
    pub size: Size,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

impl Frame {
    /// Each sample from its plane, column and row.
    pub fn new(width: usize, height: usize, sample: impl Fn(usize, usize, usize) -> u8) -> Self {
        let plane = |plane, width| (0..width * height).map(|n| sample(plane, n % width, n / width)).collect();
        let (y, u, v) = (plane(0, width), plane(1, width / 2), plane(2, width / 2));
        Self { size: Size::new(width, height).unwrap(), y, u, v }
    }

    /// Samples without any order, always the same ones for a `seed`.
    pub fn noise(width: usize, height: usize, seed: usize) -> Self {
        Self::new(width, height, |plane, x, y| {
            let mut n = (seed * 31 + plane * 7919 + x * 104_729 + y * 1_299_709 + 1) as u32;
            for _ in 0..3 {
                n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
            }
            (n >> 24) as u8
        })
    }

    /// The same in 4:2:0, with the first half of the rows of colour.
    pub fn halved(mut self) -> Self {
        let half = self.u.len() / 2;
        self.u.truncate(half);
        self.v.truncate(half);
        self
    }

    pub fn picture(&self) -> Picture<'_> {
        Picture::new(self.size, &self.y, &self.u, &self.v).unwrap()
    }
}
