use std::io::{Error, ErrorKind, Result};

use st_send::{Packet, Picture, Sound};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Longer than any picture. More than this is no message.
const LONGEST: usize = 16 << 20;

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
}

/// What `streamer-out` says about the recording with this number: the name of the file that it writes, or none when it
/// cannot write one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub run: u64,
    pub file: Option<String>,
}

/// Something that is said over the socket. Its first byte is its kind.
pub trait Said: Sized {
    fn to_bytes(&self) -> Vec<u8>;

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self>;
}

const BEGIN: u8 = 1;
const PICTURE: u8 = 2;
const KEY_PICTURE: u8 = 3;
const SOUND: u8 = 4;
const END: u8 = 5;
const WRITES: u8 = 6;
const FAILS: u8 = 7;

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
            _ => return None,
        })
    }
}

impl Said for Answer {
    fn to_bytes(&self) -> Vec<u8> {
        let kind = if self.file.is_some() { WRITES } else { FAILS };
        bytes(kind, self.run.to_be_bytes(), self.file.as_deref().unwrap_or_default().as_bytes())
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let (run, name) = rest.split_first_chunk()?;
        let file = match kind {
            WRITES => Some(String::from_utf8(name.to_vec()).ok()?),
            FAILS => None,
            _ => return None,
        };
        Some(Self { run: u64::from_be_bytes(*run), file })
    }
}

/// Says it whole, or fails.
pub async fn say(to: &mut (impl AsyncWrite + Unpin), what: &impl Said) -> Result<()> {
    let bytes = what.to_bytes();
    let length = u32::try_from(bytes.len()).map_err(Error::other)?;
    to.write_all(&[&length.to_be_bytes()[..], &bytes].concat()).await
}

/// The next thing that is said, or none when the other side has hung up. It is not to be broken off.
pub async fn hear<T: Said>(from: &mut (impl AsyncRead + Unpin)) -> Result<Option<T>> {
    let mut length = [0; 4];
    match from.read_exact(&mut length).await {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    };
    let length = u32::from_be_bytes(length) as usize;
    let wrong = || Error::new(ErrorKind::InvalidData, "that is no message");
    if !(1..=LONGEST).contains(&length) {
        return Err(wrong());
    }
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).await?;
    T::from_bytes(bytes[0], &bytes[1..]).map(Some).ok_or_else(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn heard<T: Said>(mut bytes: &[u8]) -> Result<Option<T>> {
        hear(&mut bytes).await
    }

    #[tokio::test]
    async fn everything_is_heard_as_it_was_said() {
        let picture = |slot, is_key| {
            Message::Packet(Packet::Picture(Picture { slot, is_key, data: vec![0, 0, 1, 0x65] }))
        };
        let messages = [
            Message::Begin { run: u64::MAX, config: vec![0x11, 0x90] },
            Message::Begin { run: 1, config: Vec::new() },
            picture(53_956_800_000, true),
            picture(-1, false),
            Message::Packet(Packet::Sound(Sound { at: -1024, data: vec![7; 300] })),
            Message::End,
        ];
        let mut bytes = Vec::new();
        for message in &messages {
            say(&mut bytes, message).await.unwrap();
        }
        let mut rest = &bytes[..];
        for message in messages {
            assert_eq!(hear(&mut rest).await.unwrap(), Some(message));
        }
        assert_eq!(hear::<Message>(&mut rest).await.unwrap(), None);

        for file in [Some("2026-12-31 17-00-05.mkv".to_owned()), None] {
            let (answer, mut bytes) = (Answer { run: 3, file }, Vec::new());
            say(&mut bytes, &answer).await.unwrap();
            assert_eq!(heard(&bytes).await.unwrap(), Some(answer));
        }
    }

    #[tokio::test]
    async fn what_is_no_message_is_refused() {
        let long = (LONGEST as u32 + 1).to_be_bytes();
        let wrong: [&[u8]; 6] = [
            &[0, 0, 0, 0],
            &[0, 0, 0, 1, 99],
            &[0, 0, 0, 9, 99, 0, 0, 0, 0, 0, 0, 0, 1],
            &[0, 0, 0, 8, PICTURE, 0, 0, 0, 0, 0, 0, 1],
            &[0, 0, 0, 9, WRITES, 0, 0, 0, 0, 0, 0, 0, 1],
            &long,
        ];
        for bytes in wrong {
            assert_eq!(
                heard::<Message>(bytes).await.unwrap_err().kind(),
                ErrorKind::InvalidData,
                "{bytes:?}"
            );
        }
        let cut = heard::<Message>(&[0, 0, 0, 9, PICTURE, 0]).await.unwrap_err();
        assert_eq!(cut.kind(), ErrorKind::UnexpectedEof);
        let no_text = [0, 0, 0, 10, WRITES, 0, 0, 0, 0, 0, 0, 0, 1, 0xff];
        assert_eq!(heard::<Answer>(&no_text).await.unwrap_err().kind(), ErrorKind::InvalidData);
        let of_the_engine = [0, 0, 0, 9, PICTURE, 0, 0, 0, 0, 0, 0, 0, 1];
        assert_eq!(heard::<Answer>(&of_the_engine).await.unwrap_err().kind(), ErrorKind::InvalidData);
    }

    /// Every picture has to fit, and nobody makes the other side take all of its memory.
    #[tokio::test]
    async fn the_longest_one_is_heard() {
        let picture = |bytes| Picture { slot: 1, is_key: true, data: vec![1; bytes] };
        let mut bytes = Vec::new();
        say(&mut bytes, &Message::Packet(Packet::Picture(picture(LONGEST - 9)))).await.unwrap();
        assert!(heard::<Message>(&bytes).await.unwrap().is_some());
    }
}
