//! What FLV wants to know of H.264.

const PARAMETERS_OF_STREAM: u8 = 7;
const PARAMETERS_OF_PICTURE: u8 = 8;
const DELIMITER: u8 = 9;

/// The profile whose record says how the colour is stored. Those above it are not used for a broadcast.
const HIGH: u8 = 100;

/// The units of a picture with start codes, without these codes.
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let codes = || data.windows(3).enumerate().filter(|(_, bytes)| *bytes == [0, 0, 1]).map(|(at, _)| at);
    let ends = codes().skip(1).chain([data.len()]);
    codes().zip(ends).filter_map(|(code, end)| {
        let unit = &data[code + 3..end];
        // A longer start code begins with one more 0, and no unit ends with one.
        let last = unit.iter().rposition(|byte| *byte != 0)?;
        Some(&unit[..=last])
    })
}

fn kind(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

/// What a decoder has to know first (AVCDecoderConfigurationRecord), when the picture says it.
pub fn record(data: &[u8]) -> Option<Vec<u8>> {
    let find = |wanted| units(data).find(|unit| kind(unit) == wanted);
    let (stream, picture) = (find(PARAMETERS_OF_STREAM)?, find(PARAMETERS_OF_PICTURE)?);
    let [_, profile, compatible, level, ..] = *stream else { return None };
    // Lengths have four bytes, and there is one set of each kind.
    let mut record = vec![1, profile, compatible, level, 0xff, 0xe1];
    record.extend(u16::try_from(stream.len()).ok()?.to_be_bytes());
    record.extend(stream);
    record.push(1);
    record.extend(u16::try_from(picture.len()).ok()?.to_be_bytes());
    record.extend(picture);
    if profile == HIGH {
        // 4:2:0, eight bits for the brightness and the colour, and no further sets.
        record.extend([0xfd, 0xf8, 0xf8, 0]);
    }
    Some(record)
}

/// The picture with a length before each unit. What the record has already is left out.
pub fn with_lengths(data: &[u8]) -> Vec<u8> {
    let mut picture = Vec::with_capacity(data.len() + 16);
    for unit in units(data) {
        if ![PARAMETERS_OF_STREAM, PARAMETERS_OF_PICTURE, DELIMITER].contains(&kind(unit)) {
            picture.extend((unit.len() as u32).to_be_bytes());
            picture.extend(unit);
        }
    }
    picture
}

const CODE: [u8; 4] = [0, 0, 0, 1];

/// The sets of a record with start codes, as a decoder wants them before a key picture.
pub fn sets(record: &[u8]) -> Option<Vec<u8>> {
    // What is before the sets says the same as they do.
    let mut rest = record.get(5..)?;
    let mut sets = Vec::new();
    // Those of the stream, and then those of a picture. The bits above the first number are all 1.
    for bits in [0x1f, 0xff] {
        let (count, mut more) = rest.split_first()?;
        for _ in 0..count & bits {
            let (length, set) = more.split_first_chunk()?;
            let (set, behind) = set.split_at_checked(u16::from_be_bytes(*length).into())?;
            sets.extend(CODE);
            sets.extend(set);
            more = behind;
        }
        rest = more;
    }
    Some(sets)
}

/// A picture with start codes again. Of one that is cut off there is what came.
pub fn with_codes(mut units: &[u8]) -> Vec<u8> {
    let mut picture = Vec::with_capacity(units.len());
    while let Some((length, rest)) = units.split_first_chunk() {
        let (unit, rest) = rest.split_at(rest.len().min(u32::from_be_bytes(*length) as usize));
        picture.extend(CODE);
        picture.extend(unit);
        units = rest;
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_are_found_between_long_and_short_codes() {
        let data = [
            0, 0, 0, 1, 9, 0x10, 0, 0, 1, 0x67, 5, 0, 0, 3, 1, 0, 0, 0, 1, 0x65, 7, 0, 0, 0, 0, 1, 0, 0, 1, 6,
        ];
        let found: Vec<_> = units(&data).collect();
        assert_eq!(found, [&[9, 0x10][..], &[0x67, 5, 0, 0, 3, 1], &[0x65, 7], &[6]]);
        assert_eq!(units(&[1, 2, 3]).count(), 0);
        assert_eq!(units(&[]).count(), 0);
    }

    #[test]
    fn a_record_has_both_sets() {
        let high = [0, 0, 1, 0x67, 100, 0, 51, 0xac, 0, 0, 1, 0x68, 0xee, 0x3c, 0, 0, 1, 0x65, 1];
        let expected = [1, 100, 0, 51, 0xff, 0xe1, 0, 5, 0x67, 100, 0, 51, 0xac, 1, 0, 3, 0x68, 0xee, 0x3c];
        assert_eq!(record(&high).unwrap(), [&expected[..], &[0xfd, 0xf8, 0xf8, 0]].concat());
        let main = [0, 0, 1, 0x67, 77, 0, 30, 0, 0, 1, 0x68, 0xee];
        assert_eq!(
            record(&main).unwrap(),
            [1, 77, 0, 30, 0xff, 0xe1, 0, 4, 0x67, 77, 0, 30, 1, 0, 2, 0x68, 0xee]
        );
    }

    #[test]
    fn there_is_no_record_without_both() {
        assert_eq!(record(&[0, 0, 1, 0x67, 77, 0, 30, 0, 0, 1, 0x65]), None);
        assert_eq!(record(&[0, 0, 1, 0x68, 0xee, 0, 0, 1, 0x65]), None);
        assert_eq!(record(&[0, 0, 1, 0x67, 77, 0, 0, 0, 1, 0x68, 0xee]), None, "it is cut off");
    }

    #[test]
    fn a_picture_has_lengths_and_only_what_the_record_has_not() {
        let data =
            [0, 0, 0, 1, 9, 0x10, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 1, 6, 3, 0, 0, 1, 0x65, 4, 5];
        assert_eq!(with_lengths(&data), [0, 0, 0, 2, 6, 3, 0, 0, 0, 3, 0x65, 4, 5]);
    }

    #[test]
    fn a_picture_and_its_sets_come_back() {
        let sets_of = [0, 0, 0, 1, 0x67, 77, 0, 30, 5, 0, 0, 0, 1, 0x68, 0xee, 0x3c];
        let picture = [0, 0, 0, 1, 6, 3, 0, 0, 0, 1, 0x65, 4, 5];
        let data = [&sets_of[..], &picture].concat();
        assert_eq!(sets(&record(&data).unwrap()).unwrap(), sets_of);
        assert_eq!(with_codes(&with_lengths(&data)), picture);
    }

    #[test]
    fn what_is_cut_off_is_bearable() {
        assert_eq!(with_codes(&[0, 0, 0, 9, 0x65, 4]), [0, 0, 0, 1, 0x65, 4]);
        assert_eq!(with_codes(&[0, 0, 0]), []);
        let record = record(&[0, 0, 1, 0x67, 77, 0, 30, 0, 0, 1, 0x68, 0xee]).unwrap();
        for length in 0..record.len() {
            assert_eq!(sets(&record[..length]), None, "{length} bytes");
        }
    }
}
