//! The marker of TEST: a code in the lower right corner of each picture, by which the rig test finds a picture that was
//! lost. It says a number and a time, as the one of the stream's OBS did.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use burn_geom::burn_regions::{BurnSlot, slot_rect};
use burn_geom::code::{Payload, render_payload_qr};
use grid_source::{Grid, Slot};
use st_picture::Picture;

/// The number that the stream computers have in the rig test.
const PLACE: u32 = 911_004;
const BLACK: u8 = 16;
const WHITE: u8 = 235;
const GREY: u8 = 128;
/// So many slots after TEST was needed the last time its pictures are made. More than one waits for its turn.
const AFTER: u64 = 90;

/// A picture of the strih for PRO, and with the marker for TEST.
#[derive(Clone, Debug, PartialEq)]
pub struct Twin<P> {
    pub plain: P,
    /// Only while TEST is needed.
    pub marked: Option<P>,
}

/// Whether TEST is needed. Whoever takes the pictures says so, and whoever keeps them asks.
#[derive(Clone, Debug, Default)]
pub struct Need(Arc<AtomicU64>);

impl Need {
    /// It is needed in this slot.
    pub fn tell(&self, slot: Slot) {
        self.0.store(slot.0, Ordering::Relaxed);
    }

    /// Whether the picture of this slot is needed with a marker.
    pub fn is_there(&self, slot: Slot) -> bool {
        slot.0.saturating_sub(self.0.load(Ordering::Relaxed)) < AFTER
    }
}

/// Draws the marker into copies of pictures.
#[derive(Debug)]
pub(crate) struct Marker {
    grid: Grid,
    /// How long after it was captured a picture goes out.
    latency_ms: u32,
    planes: [Vec<u8>; 3],
}

impl Marker {
    pub fn new(grid: Grid, latency_ms: u32) -> Self {
        Self { grid, latency_ms, planes: Default::default() }
    }

    /// The picture of a slot with its number, and with the time when it goes out.
    pub fn draw(&mut self, picture: &Picture, slot: Slot) -> anyhow::Result<Picture<'_>> {
        for (own, plane) in self.planes.iter_mut().zip(picture.planes()) {
            own.clear();
            own.extend_from_slice(plane);
        }
        let size = picture.size();
        let place = slot_rect(BurnSlot::BottomRight, size.width() as u32, size.height() as u32);
        let place = place.context("the marker does not fit into the picture")?;
        let gen_ts_ns = self.grid.start_ns(slot) + i64::from(self.latency_ms) * 1_000_000;
        // It begins anew after some four years.
        let code = render_payload_qr(&Payload { run_id: PLACE, frame_id: slot.0 as u32, gen_ts_ns }, place.w);
        let [left, top] = [place.x, place.y].map(|at| at as usize);
        let [y, u, v] = &mut self.planes;
        for (row, code) in y.chunks_exact_mut(size.width()).skip(top).zip(code.rows()) {
            for (pixel, code) in row[left..].iter_mut().zip(code) {
                *pixel = if code.0[0] < 128 { BLACK } else { WHITE };
            }
        }
        // The colour has half the columns, and in 4:2:0 half the rows too.
        let rows = if picture.is_halved() { 2 } else { 1 };
        let (columns, rows) = (
            left / 2..(left + place.w as usize).div_ceil(2),
            top / rows..(top + place.h as usize).div_ceil(rows),
        );
        for plane in [u, v] {
            for row in plane.chunks_exact_mut(size.width() / 2).take(rows.end).skip(rows.start) {
                row[columns.clone()].fill(GREY);
            }
        }
        let [y, u, v] = &self.planes;
        Ok(Picture::new(size, y, u, v)?)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use rqrr::PreparedImage;
    use st_picture::{Plan, Program, Size, cpu};

    use super::*;

    const SLOT: Slot = Slot(53_956_800_007);

    /// The side of the corner in which it is looked for.
    const CORNER: usize = 360;

    /// The one code in a square picture, and how far from the lower right corner it is, across and down.
    fn read(side: usize, bright: Vec<u8>) -> (Payload, [u32; 2]) {
        let mut picture = PreparedImage::prepare_from_greyscale(side, side, |x, y| bright[y * side + x]);
        let codes = picture.detect_grids();
        let [code] = &codes[..] else { panic!("{} codes", codes.len()) };
        let middle = [0, 1].map(|way| {
            let corners = code.bounds.map(|corner| [corner.x, corner.y][way]);
            side as u32 - corners.iter().sum::<i32>() as u32 / 4
        });
        (Payload::decode(&code.decode().unwrap().1).unwrap(), middle)
    }

    #[test]
    fn each_picture_says_its_number_and_its_time() {
        let size = Size::new(1920, 1080).unwrap();
        let grid = Grid::new(NonZeroU32::new(30).unwrap());
        let mut marker = Marker::new(grid, 893);
        // 302 pixels, 40 from the edges.
        let is_code = |x: usize, y: usize| (1578..1880).contains(&x) && (738..1040).contains(&y);
        for (n, rows) in [(0, 1080), (1, 540)] {
            let bright: Vec<_> = (0..1920 * 1080).map(|at| (at / 9600) as u8).collect();
            let colour: Vec<_> = (0..960 * rows).map(|at| (at % 97) as u8).collect();
            let picture = Picture::new(size, &bright, &colour, &colour).unwrap();
            let marked = marker.draw(&picture, SLOT.later(n)).unwrap();
            assert_eq!(marked.is_halved(), rows == 540);

            let gen_ts_ns = grid.start_ns(SLOT.later(n)) + 893_000_000;
            let says = Payload { run_id: 911_004, frame_id: (SLOT.0 + n) as u32, gen_ts_ns };
            let [y, u, v] = marked.planes();
            let last = y.chunks(1920).skip(1080 - CORNER);
            let corner: Vec<_> = last.flat_map(|row| &row[1920 - CORNER..]).copied().collect();
            let is_right = |(payload, at): (Payload, [u32; 2]), middle: u32| {
                assert!(
                    payload == says && at.iter().all(|at| at.abs_diff(middle) <= middle / 20),
                    "{payload:?} {at:?}"
                );
            };
            is_right(read(CORNER, corner.clone()), 191);
            // As the encoder gets it, twice as wide and as high.
            let (small, grey) = (Size::new(CORNER, CORNER).unwrap(), vec![128; CORNER * CORNER / 2]);
            let mut program = Program::of(small);
            let first = Picture::new(small, &corner, &grey, &grey).unwrap();
            cpu::draw(&Plan { first, fade: None }, &mut program).unwrap();
            is_right(read(2 * CORNER, program.y().to_vec()), 382);

            for (at, (new, old)) in y.iter().zip(&bright).enumerate() {
                assert!(new == old || is_code(at % 1920, at / 1920), "{at}");
            }
            for (at, ((u, v), old)) in u.iter().zip(v).zip(&colour).enumerate() {
                let is_code = is_code(at % 960 * 2, at / 960 * 1080 / rows);
                assert_eq!([*u, *v], if is_code { [128; 2] } else { [*old; 2] }, "{at}");
            }
        }
    }

    #[test]
    fn test_is_needed_for_a_while_after_somebody_asked() {
        let need = Need::default();
        assert!(!need.is_there(SLOT));
        need.clone().tell(SLOT);
        // Those that come are of later slots than those that go out.
        assert_eq!([0, 27, 89, 90].map(|n| need.is_there(SLOT.later(n))), [true, true, true, false]);
        assert!(need.is_there(SLOT.back(1)));
    }
}
