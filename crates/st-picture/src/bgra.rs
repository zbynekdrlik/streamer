use crate::{Error, Size};

/// 1 in what the colours are multiplied with.
const ONE: i32 = 1 << 16;

/// The brightness out of blue, green and red in BT.709, in the limited range.
const Y: [i32; 3] = [4064, 40_254, 11_966];
const U: [i32; 3] = [28_785, -22_189, -6596];
const V: [i32; 3] = [-2640, -26_145, 28_785];

/// Makes a picture of a web page one of a source: the planes of 4:2:2 one after the other, as
/// [`Picture::in_one`](crate::Picture::in_one) takes them.
///
/// A page comes in blue, green, red and how much it covers, already multiplied with that. So over black it is just its
/// colours.
pub fn of_a_page(size: Size, bgra: &[u8]) -> Result<Vec<u8>, Error> {
    let (pixels, []) = bgra.as_chunks::<4>() else { return Err(Error::WrongPlanes(size)) };
    if pixels.len() != size.bright() {
        return Err(Error::WrongPlanes(size));
    }
    let mut planes = vec![0; size.bright() + 2 * size.coloured()];
    let (y, colour) = planes.split_at_mut(size.bright());
    for (y, pixel) in y.iter_mut().zip(pixels) {
        *y = (part(Y, pixel.map(i32::from), ONE) + 16) as u8;
    }
    let (u, v) = colour.split_at_mut(size.coloured());
    let (width, half) = (size.width(), size.width() / 2);
    let rows = pixels.chunks_exact(width).zip(u.chunks_exact_mut(half).zip(v.chunks_exact_mut(half)));
    for (row, (u, v)) in rows {
        // The colour of two pixels stands where the first one does, so it takes as much from the one before it as from the
        // one after it.
        let mut before = row[0];
        let (pairs, _) = row.as_chunks::<2>();
        for ([here, after], (u, v)) in pairs.iter().zip(u.iter_mut().zip(v)) {
            let sum =
                std::array::from_fn(|n| i32::from(before[n]) + 2 * i32::from(here[n]) + i32::from(after[n]));
            *u = (part(U, sum, 4 * ONE) + 128) as u8;
            *v = (part(V, sum, 4 * ONE) + 128) as u8;
            before = *after;
        }
    }
    Ok(planes)
}

/// The nearest whole number to these colours, each so many times, of `whole`.
fn part([b, g, r]: [i32; 3], colours: [i32; 4], whole: i32) -> i32 {
    (b * colours[0] + g * colours[1] + r * colours[2] + whole / 2).div_euclid(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Y, U and V of a picture with one colour.
    fn flat(bgr: [u8; 3]) -> [u8; 3] {
        let size = Size::new(4, 2).unwrap();
        let [b, g, r] = bgr;
        let planes = of_a_page(size, &[b, g, r, 255].repeat(8)).unwrap();
        let (y, colour) = planes.split_at(8);
        let (u, v) = colour.split_at(4);
        for plane in [y, u, v] {
            assert!(plane.iter().all(|sample| *sample == plane[0]), "{planes:?}");
        }
        [y[0], u[0], v[0]]
    }

    /// As the standard says it, in fractions.
    fn right([b, g, r]: [u8; 3]) -> [f64; 3] {
        let [b, g, r] = [b, g, r].map(|colour| f64::from(colour) / 255.0);
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
    }

    #[test]
    fn a_colour_is_that_of_the_standard() {
        assert_eq!(flat([0, 0, 0]), [16, 128, 128]);
        assert_eq!(flat([255, 255, 255]), [235, 128, 128]);
        assert_eq!(flat([0, 0, 255]), [63, 102, 240]);
        assert_eq!(flat([0, 255, 0]), [173, 42, 26]);
        assert_eq!(flat([255, 0, 0]), [32, 240, 118]);
        let steps = || (0..=255).step_by(15);
        for (b, g, r) in steps().flat_map(|b| steps().flat_map(move |g| steps().map(move |r| (b, g, r)))) {
            let (is, wanted) = (flat([b, g, r]), right([b, g, r]));
            let off = is.iter().zip(wanted).map(|(is, wanted)| (f64::from(*is) - wanted).abs());
            assert!(off.fold(0.0, f64::max) < 0.51, "{:?}: {is:?} and not {wanted:?}", [b, g, r]);
        }
    }

    #[test]
    fn each_sample_is_in_its_place() {
        let size = Size::new(4, 2).unwrap();
        let mut bgra = [0, 0, 0, 255].repeat(8);
        // Blue in the second pixel of the first row, and in the third one of the second.
        bgra[4] = 255;
        bgra[6 * 4] = 255;
        let planes = of_a_page(size, &bgra).unwrap();
        assert_eq!(planes[..8], [16, 32, 16, 16, 16, 16, 32, 16]);
        // A quarter of it for the pixel before and for that after it, half of it for the pixel itself.
        assert_eq!(planes[8..12], [156, 156, 128, 184]);
        assert_eq!(planes[12..], [125, 125, 128, 123]);
    }

    #[test]
    fn what_covers_less_is_over_black() {
        let size = Size::new(2, 1).unwrap();
        assert_eq!(
            of_a_page(size, &[50, 60, 70, 0].repeat(2)),
            of_a_page(size, &[50, 60, 70, 255].repeat(2))
        );
    }

    #[test]
    fn another_size_is_refused() {
        let size = Size::new(2, 1).unwrap();
        for length in [0, 4, 7, 9, 12] {
            assert_eq!(of_a_page(size, &[0; 12][..length]), Err(Error::WrongPlanes(size)), "{length}");
        }
    }
}
