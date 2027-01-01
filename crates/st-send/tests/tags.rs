//! What goes over one connection.

use st_send::{Kind, Packet, Picture, Reader, Sound, Tag, Tags};

const CONFIG: [u8; 2] = [0x11, 0x90];
/// Any place on the grid that is not 0. It is a real one, for the size of the numbers.
const FIRST: i64 = 53_956_800_000;

/// The sets of a stream, of which `level` is one byte.
fn sets(level: u8) -> Vec<u8> {
    vec![0, 0, 0, 1, 0x67, 77, 0, level, 0, 0, 1, 0x68, 0xee]
}

fn key(slot: i64, level: u8) -> Packet {
    let data = [sets(level), vec![0, 0, 1, 0x65, slot as u8 | 1]].concat();
    Packet::Picture(Picture { slot, is_key: true, data })
}

fn other(slot: i64) -> Packet {
    Packet::Picture(Picture { slot, is_key: false, data: vec![0, 0, 1, 0x41, slot as u8 | 1] })
}

fn sound(at: i64) -> Packet {
    Packet::Sound(Sound { at, data: vec![0x21, 7] })
}

/// The kind, the time and the first bytes, which say what it is.
fn short(tags: &[Tag]) -> Vec<(Kind, u32, [u8; 2])> {
    tags.iter().map(|tag| (tag.kind, tag.ms, [tag.body[0], tag.body[1]])).collect()
}

#[test]
fn it_begins_with_what_the_decoders_need_and_a_key_picture() {
    let mut tags = Tags::new(&CONFIG);
    assert_eq!(tags.of(&other(FIRST - 1)), [], "nobody could see it");
    let first = tags.of(&key(FIRST, 30));
    let record = [1, 77, 0, 30, 0xff, 0xe1, 0, 4, 0x67, 77, 0, 30, 1, 0, 2, 0x68, 0xee];
    let picture = [0, 0, 0, 2, 0x65, FIRST as u8 | 1];
    let expected = [
        (Kind::Picture, [&[0x17, 0, 0, 0, 0][..], &record].concat()),
        (Kind::Sound, vec![0xaf, 0, 0x11, 0x90]),
        (Kind::Picture, [&[0x17, 1, 0, 0, 0][..], &picture].concat()),
    ];
    assert_eq!(first, expected.map(|(kind, body)| Tag { kind, ms: 0, body }));
    let next = [0x27, 1, 0, 0, 0, 0, 0, 0, 2, 0x41, (FIRST + 1) as u8 | 1];
    assert_eq!(tags.of(&other(FIRST + 1)), [Tag { kind: Kind::Picture, ms: 33, body: next.into() }]);
}

#[test]
fn picture_and_sound_count_from_the_same_moment() {
    let mut tags = Tags::new(&CONFIG);
    tags.of(&key(FIRST, 30));
    let ms = |tags: &mut Tags, packet| tags.of(&packet)[0].ms;
    // A picture that was left out is missing in the times as well.
    assert_eq!([1, 2, 4, 30, 5400].map(|n| ms(&mut tags, other(FIRST + n))), [33, 67, 133, 1000, 180_000]);
    let at = |n| sound(FIRST * 1600 + n);
    assert_eq!([0, 23, 24, 1024, 48_000].map(|n| ms(&mut tags, at(n))), [0, 0, 1, 21, 1000]);
    assert_eq!(tags.of(&at(300))[0].body, [0xaf, 1, 0x21, 7]);
}

#[test]
fn sound_that_comes_before_the_first_picture_waits_for_it() {
    let mut tags = Tags::new(&CONFIG);
    let start = FIRST * 1600;
    for at in [-2048, -1024, -1, 0, 1023] {
        assert_eq!(tags.of(&sound(start + at)), []);
    }
    let begin = short(&tags.of(&key(FIRST, 30)));
    let (header, sound) = ((Kind::Sound, 0, [0xaf, 0]), |ms| (Kind::Sound, ms, [0xaf, 1]));
    let picture = |what| (Kind::Picture, 0, [0x17, what]);
    assert_eq!(
        begin,
        [picture(0), header, picture(1), sound(0), sound(21)],
        "what is from before it is left out"
    );
    assert_eq!(short(&tags.of(&other(FIRST + 1))), [(Kind::Picture, 33, [0x27, 1])], "it is sent once");
}

#[test]
fn only_the_newest_sound_waits() {
    let mut tags = Tags::new(&CONFIG);
    for n in 0..150 {
        tags.of(&sound(FIRST * 1600 + n * 1024));
    }
    let begin = tags.of(&key(FIRST, 30));
    assert_eq!(begin.len(), 3 + 100);
    assert_eq!(begin[3].ms, 50 * 1024 / 48 + 1);
}

/// The encoder began anew, with another setting.
#[test]
fn a_decoder_is_told_when_the_stream_changes() {
    let mut tags = Tags::new(&CONFIG);
    tags.of(&key(FIRST, 30));
    let picture = |ms, first, what| (Kind::Picture, ms, [first, what]);
    assert_eq!(short(&tags.of(&key(FIRST + 60, 30))), [picture(2000, 0x17, 1)], "it knows it already");
    let changed = tags.of(&key(FIRST + 120, 31));
    assert_eq!(short(&changed), [picture(4000, 0x17, 0), picture(4000, 0x17, 1)]);
    assert_eq!(short(&tags.of(&key(FIRST + 180, 31))), [picture(6000, 0x17, 1)]);
}

/// Without its sets a key picture is no beginning. Later the decoder has them.
#[test]
fn a_key_picture_without_the_sets_does_not_begin() {
    let bare = |slot| Packet::Picture(Picture { slot, is_key: true, data: vec![0, 0, 1, 0x65, 1] });
    let mut tags = Tags::new(&CONFIG);
    assert_eq!(tags.of(&bare(FIRST)), []);
    assert_eq!(tags.of(&key(FIRST + 1, 30)).len(), 3);
    assert_eq!(short(&tags.of(&bare(FIRST + 2))), [(Kind::Picture, 33, [0x17, 1])]);
}

/// All codes are the long ones afterwards, which is the same to a decoder.
fn long(packet: Packet, first: i64) -> Packet {
    let Packet::Picture(Picture { slot, is_key, data }) = packet else { return packet };
    let mut units = Vec::new();
    for (n, byte) in data.iter().enumerate() {
        if data[n..].starts_with(&[0, 0, 1]) && (n == 0 || data[n - 1] != 0) {
            units.push(0);
        }
        units.push(*byte);
    }
    Packet::Picture(Picture { slot: slot - first, is_key, data: units })
}

#[test]
fn what_comes_back_is_what_was_sent() {
    let (mut tags, mut reader) = (Tags::new(&CONFIG), Reader::default());
    let (mut sent, mut came) = (Vec::new(), Vec::new());
    for n in 0..5000 {
        let mut packets = Vec::new();
        // Some are left out, and the decoder is to know something else from 3000 on.
        if n % 700 != 699 {
            let level = if n < 3000 { 30 } else { 31 };
            packets.push(if n % 60 == 0 { key(FIRST + n, level) } else { other(FIRST + n) });
        }
        // As many pieces as there are in as many slots, from a place on that is no whole ms, and one is missing.
        for piece in (n * 1600 / 1024..(n + 1) * 1600 / 1024).filter(|piece| *piece != 2000) {
            packets.push(sound(FIRST * 1600 + 7 + piece * 1024));
        }
        for packet in packets {
            came.extend(tags.of(&packet).iter().filter_map(|tag| reader.read(tag)));
            sent.push(packet);
        }
    }
    let first_sound = |packets: &[Packet]| {
        packets.iter().find_map(|it| if let Packet::Sound(it) = it { Some(it.at) } else { None }).unwrap()
    };
    // The sound keeps the place of its first piece, to the next ms, and after a hole it has a new one.
    let (begins, mut off) = (first_sound(&came), Vec::new());
    assert_eq!(begins, 0);
    assert_eq!(came.len(), sent.len());
    for (came, sent) in came.into_iter().zip(sent) {
        match (came, long(sent, FIRST)) {
            (Packet::Sound(came), Packet::Sound(sent)) => {
                assert_eq!(came.data, sent.data);
                off.push(came.at - (sent.at - FIRST * 1600));
            }
            (came, sent) => assert!(came == sent, "{came:?} and not {sent:?}"),
        }
    }
    off.dedup();
    assert!(off.len() <= 2 && off.iter().all(|off| off.abs() <= 24), "{off:?}");
}

#[test]
fn what_streamer_does_not_send_is_left_out() {
    let mut reader = Reader::default();
    let tag = |kind, body: &[u8]| Tag { kind, ms: 0, body: body.into() };
    for (kind, body) in [
        (Kind::Picture, &[][..]),
        (Kind::Picture, &[0x17, 1, 0]),
        (Kind::Picture, &[0x17, 2, 0, 0, 0]),
        (Kind::Picture, &[0x12, 1, 0, 0, 0, 7]),
        (Kind::Sound, &[0xaf]),
        (Kind::Sound, &[0xaf, 0, 0x11, 0x90]),
        (Kind::Sound, &[0x2f, 1, 7]),
    ] {
        assert_eq!(reader.read(&tag(kind, body)), None, "{kind:?} {body:?}");
    }
}
