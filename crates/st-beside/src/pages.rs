//! The way of PRE and POST from `streamer-pages`, which draws them.

use std::convert::Infallible;
use std::time::Duration;

use tokio::net::UnixListener;
use tokio::time::timeout;
use tracing::warn;

use crate::wire::accept;
use crate::{Said, hear};

/// It says once a second that it lives. After this it hangs.
const LIVES: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Pre,
    Post,
}

/// What `streamer-pages` says. The times are in ns since 1970.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// How the page looks from this time on: Y, U and V in 4:2:2 one after the other. It is said when it changes.
    Picture { page: Page, at_ns: i64, planes: Vec<u8> },
    /// Left and right, 48,000 a second, from this time on. A silent page says nothing.
    Sound { page: Page, at_ns: i64, frames: Vec<[f32; 2]> },
    /// Which of them can be shown as they are now: PRE and POST.
    Lives { works: [bool; 2] },
}

const PRE: u8 = 0;
const POST: u8 = 1;
const PICTURE: u8 = 1;
const SOUND: u8 = 2;
const LIVE: u8 = 3;

impl Said for Message {
    fn to_bytes(&self) -> Vec<u8> {
        let head = |kind, page: &Page, at_ns: &i64| {
            let page = match page {
                Page::Pre => PRE,
                Page::Post => POST,
            };
            [&[kind, page], &at_ns.to_be_bytes()[..]].concat()
        };
        match self {
            Self::Picture { page, at_ns, planes } => [&head(PICTURE, page, at_ns)[..], planes].concat(),
            Self::Sound { page, at_ns, frames } => {
                let mut bytes = head(SOUND, page, at_ns);
                bytes.extend(frames.as_flattened().iter().flat_map(|sample| sample.to_be_bytes()));
                bytes
            }
            Self::Lives { works: [pre, post] } => vec![LIVE, u8::from(*pre), u8::from(*post)],
        }
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind == LIVE {
            let [pre @ 0..=1, post @ 0..=1] = rest else { return None };
            return Some(Self::Lives { works: [*pre == 1, *post == 1] });
        }
        let (page, rest) = rest.split_first()?;
        let page = match *page {
            PRE => Page::Pre,
            POST => Page::Post,
            _ => return None,
        };
        let (at_ns, data) = rest.split_first_chunk()?;
        let at_ns = i64::from_be_bytes(*at_ns);
        match kind {
            PICTURE => Some(Self::Picture { page, at_ns, planes: data.to_vec() }),
            SOUND => {
                let (samples, []) = data.as_chunks::<4>() else { return None };
                let (frames, []) = samples.as_chunks::<2>() else { return None };
                let frames = frames.iter().map(|frame| frame.map(f32::from_be_bytes)).collect();
                Some(Self::Sound { page, at_ns, frames })
            }
            _ => None,
        }
    }
}

/// Hears what `streamer-pages` says. `hears` gets none when it is gone: a new one is let in then.
///
/// The addresses of the pages it knows by itself. On each connection it says first how both of them look.
pub async fn serve(socket: UnixListener, mut hears: impl FnMut(Option<Message>)) -> Infallible {
    loop {
        let mut pages = accept(&socket, "streamer-pages").await;
        let why = loop {
            match timeout(LIVES, hear(&mut pages)).await {
                Ok(Ok(Some(message))) => hears(Some(message)),
                Ok(Ok(None)) => break "it hung up".into(),
                Ok(Err(e)) => break e.to_string(),
                Err(_) => break "it says nothing any more".into(),
            }
        };
        warn!("streamer-pages is gone: {why}");
        hears(None);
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
        for message in [
            Message::Picture { page: Page::Pre, at_ns: 1_798_560_000_000_000_000, planes: vec![1, 2, 3] },
            Message::Picture { page: Page::Post, at_ns: -1, planes: Vec::new() },
            Message::Sound { page: Page::Post, at_ns: 7, frames: vec![[0.5, -0.25], [1.5, f32::MIN]] },
            Message::Lives { works: [true, false] },
            Message::Lives { works: [false, true] },
        ] {
            assert_eq!(heard(&message.to_bytes()), Some(message));
        }
    }

    #[test]
    fn what_is_no_message_is_refused() {
        let at = [0; 8];
        let wrong = [
            vec![PICTURE],
            vec![PICTURE, PRE, 0, 0],
            [&[PICTURE, 2], &at[..]].concat(),
            [&[SOUND, PRE], &at[..], &[0; 4]].concat(),
            [&[SOUND, PRE], &at[..], &[0; 9]].concat(),
            [&[4, PRE], &at[..]].concat(),
            vec![LIVE, 1],
            vec![LIVE, 1, 2],
        ];
        for bytes in wrong {
            assert_eq!(heard::<Message>(&bytes), None, "{bytes:?}");
        }
    }
}
