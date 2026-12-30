//! The picture that is broadcast, in the size of the sources: for NDI, which has it as OBS sent it. The processor makes it
//! while the broadcast goes on, so this is made to be fast, too.

use crate::{Error, Picture, Plan, Share, Size};

/// All of it in 4:2:0 and 8 bits, without gaps: the brightness, and after it the colour, U and V in turns (NV12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plain {
    size: Size,
    bytes: Vec<u8>,
}

impl Plain {
    /// For sources of this size. It is not black, it is only room for a picture.
    pub fn of(size: Size) -> Result<Self, Error> {
        if !size.height().is_multiple_of(2) {
            return Err(Error::UnusableSize(size.width(), size.height()));
        }
        Ok(Self { size, bytes: vec![0; size.bright() + size.coloured()] })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Draws the picture of a plan. What is made of two samples or of a fade is rounded once.
    pub fn draw(&mut self, plan: &Plan) -> Result<(), Error> {
        plan.fits(self.size)?;
        let (y, uv) = self.bytes.split_at_mut(self.size.bright());
        let [bright, ..] = plan.first.planes();
        match &plan.fade {
            None => y.copy_from_slice(bright),
            Some((second, share)) => {
                let both = bright.iter().zip(second.planes()[0]);
                y.iter_mut().zip(both).for_each(|(new, (first, second))| *new = share.mix(*first, *second));
            }
        }
        let width = self.size.width();
        for (row, new) in uv.chunks_exact_mut(width).enumerate() {
            let first = Pairs::of(&plan.first, row);
            match &plan.fade {
                None => first.put(new),
                Some((second, share)) => first.mix(&Pairs::of(second, row), *share, new),
            }
        }
        Ok(())
    }
}

/// Of U and of V the two rows that a new row is the mean of. In 4:2:0 both are the same one.
struct Pairs<'a>([[&'a [u8]; 2]; 2]);

impl<'a> Pairs<'a> {
    fn of(picture: &Picture<'a>, new: usize) -> Self {
        let width = picture.size().width() / 2;
        let rows = if picture.is_halved() { [new, new] } else { [2 * new, 2 * new + 1] };
        let [_, u, v] = picture.planes();
        Self([u, v].map(|plane| rows.map(|row| &plane[row * width..][..width])))
    }

    /// Twice each sample, U and V.
    fn twice(&self) -> impl Iterator<Item = [u32; 2]> {
        let [u, v] = self.0.map(|[above, below]| {
            above.iter().zip(below).map(|(above, below)| u32::from(*above) + u32::from(*below))
        });
        u.zip(v).map(|(u, v)| [u, v])
    }

    fn put(&self, new: &mut [u8]) {
        for (new, twice) in new.as_chunks_mut().0.iter_mut().zip(self.twice()) {
            *new = twice.map(|sum| sum.div_ceil(2) as u8);
        }
    }

    fn mix(&self, second: &Self, share: Share, new: &mut [u8]) {
        let both = self.twice().zip(second.twice());
        for (new, (first, second)) in new.as_chunks_mut().0.iter_mut().zip(both) {
            *new = [0, 1].map(|n| share.mix_sums::<2>(first[n], second[n]));
        }
    }
}
