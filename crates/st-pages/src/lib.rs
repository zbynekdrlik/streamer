//! What `streamer-pages` tells the engine of PRE and POST. The program itself draws them with Chromium, through vstack's
//! `web-chromium`, and is there only with the feature `chromium`.

mod news;
mod run;

use std::borrow::Cow;

pub use news::News;
pub use run::run;

/// The size of a source, as the strih's program has it.
pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;

/// The part of a page's picture that is a source. Chromium may draw more on the right and at the bottom.
///
/// None when it is too small.
pub fn part(bgra: &[u8], width: usize) -> Option<Cow<'_, [u8]>> {
    if width == WIDTH && bgra.len() == 4 * WIDTH * HEIGHT {
        return Some(bgra.into());
    }
    let mut rows = bgra.chunks_exact(4 * width.max(1));
    let is_enough = width >= WIDTH && rows.len() >= HEIGHT;
    is_enough.then(|| rows.by_ref().take(HEIGHT).flat_map(|row| &row[..4 * WIDTH]).copied().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_much_is_left_out() {
        let drawn = |width: usize, height: usize| -> Vec<u8> {
            // Where it is, but for what is too much.
            let pixel = |n: usize| {
                let (x, y) = (n % width, n / width);
                if x < WIDTH && y < HEIGHT { [x as u8, (x >> 8) as u8, y as u8, 1] } else { [0; 4] }
            };
            (0..width * height).flat_map(pixel).collect()
        };
        let whole = drawn(WIDTH, HEIGHT);
        assert!(matches!(part(&whole, WIDTH), Some(Cow::Borrowed(same)) if same == whole));
        for (width, height) in [(WIDTH + 2, HEIGHT), (WIDTH, HEIGHT + 1), (WIDTH + 128, HEIGHT + 8)] {
            assert!(part(&drawn(width, height), width).is_some_and(|part| part == whole), "{width}x{height}");
        }
        for (width, height) in [(WIDTH - 2, HEIGHT + 2), (WIDTH, HEIGHT - 1), (0, 0)] {
            assert!(part(&drawn(width.max(1), height), width).is_none(), "{width}x{height}");
        }
    }
}
