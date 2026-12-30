//! The way of PRE and POST from `streamer-pages`, which draws them. The engine says which pages they are.

use std::convert::Infallible;
use std::future::pending;
use std::time::Duration;

use tokio::net::UnixListener;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::watch;
use tokio::time::timeout;
use tracing::warn;

use crate::wire::{accept, bytes_of, frames_of};
use crate::{Said, hear, say};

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

/// What the engine wants of `streamer-pages`. It says it first of all, and again when it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    /// The addresses of PRE and POST. An empty one is no page.
    pub addresses: [String; 2],
    /// Such a number becomes another one when the page is to be loaded anew.
    pub reloads: [u32; 2],
}

const WANTS: u8 = 1;

impl Said for Wants {
    fn to_bytes(&self) -> Vec<u8> {
        let ([pre, post], [first, second]) = (&self.addresses, self.reloads);
        let length = pre.len() as u32;
        let numbers = [first, second, length].map(u32::to_be_bytes);
        [&[WANTS], numbers.as_flattened(), pre.as_bytes(), post.as_bytes()].concat()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let (numbers, addresses) = rest.split_first_chunk::<12>().filter(|_| kind == WANTS)?;
        let ([first, second, length], []) = numbers.as_chunks::<4>() else { return None };
        let (pre, post) = addresses.split_at_checked(u32::from_be_bytes(*length) as usize)?;
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
        let reloads = [first, second].map(|number| u32::from_be_bytes(*number));
        Some(Self { addresses: [text(pre)?, text(post)?], reloads })
    }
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
                head(SOUND, page, at_ns).into_iter().chain(bytes_of(frames)).collect()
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
            SOUND => Some(Self::Sound { page, at_ns, frames: frames_of(data)? }),
            _ => None,
        }
    }
}

/// Tells `streamer-pages` what is wanted, and hears what it says. `hears` gets none when it is gone: a new one is let in
/// then. On each connection it says first how both pages look.
pub async fn serve(
    socket: UnixListener,
    wants: watch::Receiver<Wants>,
    mut hears: impl FnMut(Option<Message>),
) -> Infallible {
    loop {
        let (from, to) = accept(&socket, "streamer-pages").await.into_split();
        let why = tokio::select! {
            why = listen(from, &mut hears) => why,
            why = tell(to, wants.clone()) => why,
        };
        warn!("streamer-pages is gone: {why}");
        hears(None);
    }
}

/// Until it is gone. Gives why.
async fn listen(mut from: OwnedReadHalf, hears: &mut impl FnMut(Option<Message>)) -> String {
    loop {
        match timeout(LIVES, hear(&mut from)).await {
            Ok(Ok(Some(message))) => hears(Some(message)),
            Ok(Ok(None)) => return "it hung up".into(),
            Ok(Err(e)) => return e.to_string(),
            Err(_) => return "it says nothing any more".into(),
        }
    }
}

/// The same.
async fn tell(mut to: OwnedWriteHalf, mut wants: watch::Receiver<Wants>) -> String {
    loop {
        let now = wants.borrow_and_update().clone();
        if let Err(e) = say(&mut to, &now).await {
            return e.to_string();
        }
        if wants.changed().await.is_err() {
            // Nobody can want anything else any more.
            pending::<()>().await;
        }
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
    fn what_the_engine_wants_is_heard_as_it_was_said() {
        let addresses = |pre: &str, post: &str| [pre.into(), post.into()];
        for wants in [
            Wants { addresses: addresses("http://a/ž", "https://b/"), reloads: [1, u32::MAX] },
            Wants { addresses: addresses("", "http://b/"), reloads: [0, 7] },
            Wants::default(),
        ] {
            assert_eq!(heard(&wants.to_bytes()), Some(wants));
        }
        let numbers = |length: u8| [&[WANTS][..], &[0; 11], &[length]].concat();
        let wrong = [
            vec![WANTS; 12],
            [numbers(3), b"ab".to_vec()].concat(),
            [numbers(1), vec![0xff]].concat(),
            [numbers(0), vec![0xff]].concat(),
            [&[2][..], &[0; 12]].concat(),
        ];
        for bytes in wrong {
            assert_eq!(heard::<Wants>(&bytes), None, "{bytes:?}");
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
