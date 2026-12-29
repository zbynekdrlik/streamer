//! The picture for the page is divided as the page expects it.

use st_api::{Part, SourceId, VIEW};
use st_engine::Pictures;
use st_picture::{Page, Picture, Seen, Size};

#[test]
fn each_part_is_where_the_page_looks_for_it() {
    let size = Size::new(1920, 1080).unwrap();
    let whole = Page::size(size).unwrap();
    assert_eq!((whole.width(), whole.height()), (VIEW.0 as usize, VIEW.1 as usize));

    let greys = [40, 90, 140, 190];
    let planes = greys.map(|grey| (vec![grey; 1920 * 1080], vec![128; 960 * 540]));
    let sources = planes.each_ref().map(|(y, c)| Picture::new(size, y, c, c).unwrap());
    let place = Pictures::<()>::place;
    let seen = Seen { first: place(SourceId::Pro), fade: None, preview: place(SourceId::Post) };
    let mut page = Page::of(size).unwrap();
    page.draw(&sources, &seen).unwrap();

    let is = |part: Part, grey: u8| {
        let [left, top, width, height] = [part.left, part.top, part.width, part.height].map(|it| it as usize);
        let rows = page.y().chunks(whole.width()).skip(top).take(height);
        assert!(rows.flat_map(|row| &row[left..left + width]).all(|y| *y == grey), "{part:?}");
        width * height
    };
    let mut all = is(Part::PROGRAM, 90) + is(Part::PREVIEW, 140);
    for (source, grey) in SourceId::ALL.into_iter().zip(greys) {
        all += is(Part::of(source).unwrap(), grey);
    }
    assert_eq!(all, page.y().len(), "nothing is left over");
    assert_eq!(Part::of(SourceId::Unknown), None);
}
