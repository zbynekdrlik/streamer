//! The picture of the icon in the bar: the one of the page, `icon.svg` of st-ui, in 32 by 32 pixels.

/// The colour of a pixel, and none where it is clear.
pub fn pixel(x: u32, y: u32) -> Option<[u8; 3]> {
    const GROUND: [u8; 3] = [0x0f, 0x0f, 0x19];
    const FRAME: [u8; 3] = [0x4b, 0xcf, 0xc4];
    const POINT: [u8; 3] = [0xe3, 0x1d, 0x2d];
    // How far the middle of the pixel is from the middle of the picture. That one is 64 wide.
    let far = |at: u32| (2 * at + 1).abs_diff(32) as f32;
    let (x, y) = (far(x), far(y));
    // In a rectangle around the middle, by half of its width, half of its height, and how round its corners are.
    let is_in = |width: f32, height: f32, round: f32| {
        let beyond = |at: f32, half: f32| (at - (half - round)).max(0.0);
        beyond(x, width).hypot(beyond(y, height)) <= round
    };
    let is_frame = is_in(23.25, 17.25, 7.25) && !is_in(18.75, 12.75, 2.75);
    match (is_in(6.5, 6.5, 6.5), is_frame, is_in(32.0, 32.0, 14.0)) {
        (true, _, _) => Some(POINT),
        (_, true, _) => Some(FRAME),
        (_, _, true) => Some(GROUND),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::pixel;

    #[test]
    fn it_looks_like_the_icon_of_the_page() {
        let mut colours = vec![None];
        let mut rows = vec![];
        for y in 0..32 {
            let mut row = String::new();
            for x in 0..32 {
                let colour = pixel(x, y);
                if !colours.contains(&colour) {
                    colours.push(colour);
                }
                row.push([' ', '.', '#', 'o'][colours.iter().position(|known| *known == colour).unwrap()]);
            }
            rows.push(row);
        }
        let page = include_str!("../../st-ui/icon.svg");
        for colour in colours.iter().flatten() {
            let [red, green, blue] = colour;
            let name = format!("\"#{red:02x}{green:02x}{blue:02x}\"");
            assert!(page.contains(&name), "the page has no {name}");
        }
        let expected = [
            "    ........................    ",
            "   ..........................   ",
            "  ............................  ",
            " .............................. ",
            "................................",
            "................................",
            "................................",
            ".......##################.......",
            ".....######################.....",
            ".....######################.....",
            "....###..................###....",
            "....###..................###....",
            "....###..................###....",
            "....###.......oooo.......###....",
            "....###......oooooo......###....",
            "....###......oooooo......###....",
            "....###......oooooo......###....",
            "....###......oooooo......###....",
            "....###.......oooo.......###....",
            "....###..................###....",
            "....###..................###....",
            "....###..................###....",
            ".....######################.....",
            ".....######################.....",
            ".......##################.......",
            "................................",
            "................................",
            "................................",
            " .............................. ",
            "  ............................  ",
            "   ..........................   ",
            "    ........................    ",
        ];
        assert_eq!(rows, expected, "{rows:#?}");
    }
}
