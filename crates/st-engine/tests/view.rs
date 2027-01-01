//! The picture for the page is divided as the page expects it.

use std::num::NonZeroU32;

use grid_source::{Grid, Slot};
use st_api::{Part, SourceId, VIEW};
use st_beside::sound::begins_ns;
use st_engine::Pictures;
use st_picture::{Page, Picture, Size};

/// The picture of a slot and its sound get their time in two places.
#[test]
fn a_slot_begins_when_the_grid_says() {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    for slot in [0, 1, 2, 3, 53_964_420_031, 53_964_420_032] {
        assert_eq!(begins_ns(slot), grid.start_ns(Slot(slot as u64)), "{slot}");
    }
}

#[test]
fn each_part_is_where_the_page_looks_for_it() {
    let size = Size::new(1920, 1080).unwrap();
    let whole = Page::size(size).unwrap();
    assert_eq!((whole.width(), whole.height()), (VIEW.0 as usize, VIEW.1 as usize));

    let greys = [40, 90, 140, 190];
    let planes = greys.map(|grey| (vec![grey; 1920 * 1080], vec![128; 960 * 540]));
    let sources = planes.each_ref().map(|(y, c)| Picture::new(size, y, c, c).unwrap());
    let mut page = Page::of(size).unwrap();
    page.draw(&sources, Pictures::<()>::place(SourceId::Post)).unwrap();

    let is = |part: Part, grey: u8| {
        let [left, top, width, height] = [part.left, part.top, part.width, part.height].map(|it| it as usize);
        let rows = page.y().chunks(whole.width()).skip(top).take(height);
        assert!(rows.flat_map(|row| &row[left..left + width]).all(|y| *y == grey), "{part:?}");
        width * height
    };
    let mut all = is(Part::PREVIEW, 140);
    for (source, grey) in SourceId::ALL.into_iter().zip(greys) {
        all += is(Part::of(source).unwrap(), grey);
    }
    assert_eq!(all, page.y().len(), "nothing is left over");
    assert_eq!(Part::of(SourceId::Unknown), None);
}
