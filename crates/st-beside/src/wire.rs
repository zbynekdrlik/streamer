use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::sleep;
use tracing::{info, warn};

/// Longer than any picture. More than this is no message.
const LONGEST: usize = 16 << 20;

/// Between two tries to reach the engine, or to let somebody in.
const TURN: Duration = Duration::from_millis(100);

/// Something that is said over the socket. Its first byte is its kind.
pub trait Said: Sized {
    fn to_bytes(&self) -> Vec<u8>;

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self>;
}

/// Left and right of each moment, one after the other.
pub(crate) fn bytes_of(frames: &[[f32; 2]]) -> impl Iterator<Item = u8> {
    frames.as_flattened().iter().flat_map(|sample| sample.to_be_bytes())
}

pub(crate) fn frames_of(bytes: &[u8]) -> Option<Vec<[f32; 2]>> {
    let (samples, []) = bytes.as_chunks::<4>() else { return None };
    let (frames, []) = samples.as_chunks::<2>() else { return None };
    Some(frames.iter().map(|frame| frame.map(f32::from_be_bytes)).collect())
}

/// A number, or that nobody knows it.
pub(crate) fn maybe(number: Option<u64>) -> Vec<u8> {
    number.map_or(vec![0], |number| [&[1], &number.to_be_bytes()[..]].concat())
}

/// The same, and what follows it.
pub(crate) fn heard_maybe(bytes: &[u8]) -> Option<(Option<u64>, &[u8])> {
    let (is_known, rest) = bytes.split_first()?;
    match is_known {
        0 => Some((None, rest)),
        1 => rest.split_first_chunk().map(|(number, rest)| (Some(u64::from_be_bytes(*number)), rest)),
        _ => None,
    }
}

/// The next one that comes, which is this program.
pub(crate) async fn accept(socket: &UnixListener, who: &str) -> UnixStream {
    loop {
        match socket.accept().await {
            Ok((connection, _)) => {
                info!("{who} is there");
                return connection;
            }
            Err(e) => {
                warn!("{who} cannot be let in: {e}");
                sleep(TURN).await;
            }
        }
    }
}

/// The engine at this socket, as soon as it is there.
pub async fn connected(engine: &Path) -> UnixStream {
    let mut is_told = false;
    loop {
        match UnixStream::connect(engine).await {
            Ok(connection) => return connection,
            Err(e) if !std::mem::replace(&mut is_told, true) => warn!("the engine is not there: {e}"),
            Err(_) => {}
        }
        sleep(TURN).await;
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
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use tokio::io::ReadBuf;

    use super::*;

    /// A connection that broke.
    struct Broken;

    impl AsyncRead for Broken {
        fn poll_read(self: Pin<&mut Self>, _: &mut Context, _: &mut ReadBuf) -> Poll<Result<()>> {
            Poll::Ready(Err(ErrorKind::ConnectionReset.into()))
        }
    }

    #[tokio::test]
    async fn whoever_breaks_off_did_not_hang_up() {
        assert_eq!(hear::<Word>(&mut Broken).await.unwrap_err().kind(), ErrorKind::ConnectionReset);
    }

    /// Its kind and what follows.
    #[derive(Debug, PartialEq, Eq)]
    struct Word(Vec<u8>);

    impl Said for Word {
        fn to_bytes(&self) -> Vec<u8> {
            self.0.clone()
        }

        fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
            (kind < 9).then(|| Self([&[kind], rest].concat()))
        }
    }

    #[tokio::test]
    async fn what_is_said_is_heard_one_after_the_other() {
        let words = [vec![1], vec![2; 300], vec![0, 9], vec![3; LONGEST]].map(Word);
        let mut bytes = Vec::new();
        for word in &words {
            say(&mut bytes, word).await.unwrap();
        }
        let mut rest = &bytes[..];
        for word in words {
            assert!(hear(&mut rest).await.unwrap() == Some(word));
        }
        assert_eq!(hear::<Word>(&mut rest).await.unwrap(), None);
    }

    #[tokio::test]
    async fn what_is_no_message_is_refused() {
        // Nobody makes the other side take all of its memory.
        let long = (LONGEST as u32 + 1).to_be_bytes();
        for mut wrong in [&[0, 0, 0, 0][..], &[0, 0, 0, 2, 9, 1], &long] {
            assert_eq!(hear::<Word>(&mut wrong).await.unwrap_err().kind(), ErrorKind::InvalidData);
        }
        for mut cut in [&[0, 0, 0, 9, 1, 0][..], &[0, 0, 0, 9]] {
            assert_eq!(hear::<Word>(&mut cut).await.unwrap_err().kind(), ErrorKind::UnexpectedEof);
        }
    }
}
