use st_send::{Packet, Picture, Sound};

use crate::Said;

/// What the engine says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// The recording with this number begins, with the next key picture. `config` is what a decoder of the sound has to
    /// know first.
    Begin {
        run: u64,
        config: Vec<u8>,
    },
    Packet(Packet),
    /// It ends here.
    End,
    /// So many bytes of the disk stay free. It is said first of all, and again when it changes.
    Free(u64),
}

/// What `streamer-out` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The name of the file into which it writes the recording with this number, or none when it cannot write one.
    File { run: u64, name: Option<String> },
    /// It says it again and again, also while nothing is recorded.
    Room(Room),
    /// The file at this path is complete.
    Finished(String),
}

/// How it stands with the disk of the recordings, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// So much can still be recorded: none when the disk is away.
    pub left: u64,
    /// What is free on the disk, with what has to stay free. None when the disk is away.
    pub free: Option<u64>,
    /// How long the file is that is written now.
    pub file: Option<u64>,
}

/// In bytes. A disk takes no longer name, and Linux no longer path.
const LONGEST_NAME: usize = 255;
const LONGEST_PATH: usize = 4096;

const BEGIN: u8 = 1;
const PICTURE: u8 = 2;
const KEY_PICTURE: u8 = 3;
const SOUND: u8 = 4;
const END: u8 = 5;
const WRITES: u8 = 6;
const FAILS: u8 = 7;
const ROOM: u8 = 8;
const FINISHED: u8 = 9;
const FREE: u8 = 10;

/// A number, or that nobody knows it.
fn maybe(number: Option<u64>) -> Vec<u8> {
    number.map_or(vec![0], |number| [&[1], &number.to_be_bytes()[..]].concat())
}

/// The same, and what follows it.
fn heard_maybe(bytes: &[u8]) -> Option<(Option<u64>, &[u8])> {
    let (is_known, rest) = bytes.split_first()?;
    match is_known {
        0 => Some((None, rest)),
        1 => rest.split_first_chunk().map(|(number, rest)| (Some(u64::from_be_bytes(*number)), rest)),
        _ => None,
    }
}

fn bytes(kind: u8, number: [u8; 8], data: &[u8]) -> Vec<u8> {
    [&[kind], &number[..], data].concat()
}

impl Said for Message {
    fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Begin { run, config } => bytes(BEGIN, run.to_be_bytes(), config),
            Self::Packet(Packet::Picture(Picture { slot, is_key, data })) => {
                bytes(if *is_key { KEY_PICTURE } else { PICTURE }, slot.to_be_bytes(), data)
            }
            Self::Packet(Packet::Sound(Sound { at, data })) => bytes(SOUND, at.to_be_bytes(), data),
            Self::End => vec![END],
            Self::Free(free) => bytes(FREE, free.to_be_bytes(), &[]),
        }
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind == END {
            return Some(Self::End);
        }
        let (number, data) = rest.split_first_chunk()?;
        let (number, data) = (*number, data.to_vec());
        Some(match kind {
            BEGIN => Self::Begin { run: u64::from_be_bytes(number), config: data },
            PICTURE | KEY_PICTURE => {
                let (slot, is_key) = (i64::from_be_bytes(number), kind == KEY_PICTURE);
                Self::Packet(Packet::Picture(Picture { slot, is_key, data }))
            }
            SOUND => Self::Packet(Packet::Sound(Sound { at: i64::from_be_bytes(number), data })),
            FREE if data.is_empty() => Self::Free(u64::from_be_bytes(number)),
            _ => return None,
        })
    }
}

impl Said for Answer {
    fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::File { run, name: Some(name) } => bytes(WRITES, run.to_be_bytes(), name.as_bytes()),
            Self::File { run, name: None } => bytes(FAILS, run.to_be_bytes(), &[]),
            Self::Room(Room { left, free, file }) => {
                bytes(ROOM, left.to_be_bytes(), &[maybe(*free), maybe(*file)].concat())
            }
            Self::Finished(path) => [&[FINISHED], path.as_bytes()].concat(),
        }
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind == FINISHED {
            return (rest.len() <= LONGEST_PATH)
                .then(|| String::from_utf8(rest.to_vec()).ok())?
                .map(Self::Finished);
        }
        let (number, name) = rest.split_first_chunk()?;
        let number = u64::from_be_bytes(*number);
        Some(match kind {
            WRITES if name.len() <= LONGEST_NAME => {
                Self::File { run: number, name: Some(String::from_utf8(name.to_vec()).ok()?) }
            }
            FAILS => Self::File { run: number, name: None },
            ROOM => {
                let (free, rest) = heard_maybe(name)?;
                let (file, []) = heard_maybe(rest)? else { return None };
                Self::Room(Room { left: number, free, file })
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard<T: Said>(bytes: &[u8]) -> Option<T> {
        T::from_bytes(bytes[0], &bytes[1..])
    }

    #[test]
    fn everything_is_heard_as_it_was_said() {
        let picture = |slot, is_key| {
            Message::Packet(Packet::Picture(Picture { slot, is_key, data: vec![0, 0, 1, 0x65] }))
        };
        for message in [
            Message::Begin { run: u64::MAX, config: vec![0x11, 0x90] },
            Message::Begin { run: 1, config: Vec::new() },
            picture(53_956_800_000, true),
            picture(-1, false),
            Message::Packet(Packet::Sound(Sound { at: -1024, data: vec![7; 300] })),
            Message::End,
            Message::Free(5_000_000_001),
        ] {
            assert_eq!(heard(&message.to_bytes()), Some(message));
        }
        for answer in [
            Answer::File { run: 3, name: Some("2026-12-31 17-00-05.mkv".into()) },
            Answer::File { run: 3, name: None },
            Answer::Room(Room { left: 1 << 40, free: Some(1 << 41), file: None }),
            Answer::Room(Room { left: 0, free: Some(5), file: Some(u64::MAX) }),
            Answer::Room(Room { left: 0, free: None, file: Some(7) }),
            Answer::Room(Room::default()),
            Answer::Finished("/disk/2026-12-31 17-00-05 ž.mkv".into()),
        ] {
            assert_eq!(heard(&answer.to_bytes()), Some(answer));
        }
    }

    #[test]
    fn what_is_no_message_is_refused() {
        for wrong in [
            &[99][..],
            &[99, 0, 0, 0, 0, 0, 0, 0, 1],
            &[PICTURE, 0, 0, 0, 0, 0, 0, 1],
            &[WRITES, 0, 0, 0, 0, 0, 0, 0, 1],
            &[FREE, 0, 0, 0, 0, 0, 0, 0, 1, 0],
        ] {
            assert_eq!(heard::<Message>(wrong), None, "{wrong:?}");
        }
        let wrong: [&[u8]; 6] = [&[], &[0], &[0, 0, 0], &[0, 2], &[2, 0], &[0, 1, 0, 0, 0, 0, 0, 0, 1]];
        for rest in wrong {
            let room = [&[ROOM, 0, 0, 0, 0, 0, 0, 0, 1], rest].concat();
            assert_eq!(heard::<Answer>(&room), None, "{rest:?}");
        }
        let long = |length: usize| [&[WRITES, 0, 0, 0, 0, 0, 0, 0, 1][..], &vec![b'a'; length]].concat();
        assert!(heard::<Answer>(&long(255)).is_some(), "the longest name of a file");
        assert_eq!(heard::<Answer>(&long(256)), None);
        let long = |length: usize| [&[FINISHED][..], &vec![b'a'; length]].concat();
        assert!(heard::<Answer>(&long(4096)).is_some(), "the longest path");
        assert_eq!([heard::<Answer>(&long(4097)), heard(&[FINISHED, 0xff])], [None, None]);
        let no_text = [WRITES, 0, 0, 0, 0, 0, 0, 0, 1, 0xff];
        let of_the_engine = [PICTURE, 0, 0, 0, 0, 0, 0, 0, 1];
        assert_eq!([heard::<Answer>(&no_text), heard(&of_the_engine)], [None, None]);
    }
}
