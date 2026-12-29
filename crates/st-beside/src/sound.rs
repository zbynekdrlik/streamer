//! The way of the sound to `streamer-server`, which measures it for the page and lets people listen. Nothing of the
//! broadcast hangs on it.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::timeout;
use tracing::info;

use crate::wire::{accept, bytes_of, frames_of};
use crate::{Said, say};

/// So many slots may wait for a listener. Whoever is slower misses some.
const WAIT: usize = 8;
/// Whoever takes nothing for so long hangs.
const TAKES: Duration = Duration::from_secs(2);

/// What there was to hear in a slot, left and right, 48,000 a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// They go up by one. More than that is missing between two of them.
    pub slot: i64,
    /// What goes out.
    pub program: Vec<[f32; 2]>,
    /// Of the same length.
    pub preview: Vec<[f32; 2]>,
}

const HEARD: u8 = 1;

impl Said for Heard {
    fn to_bytes(&self) -> Vec<u8> {
        let head = [&[HEARD], &self.slot.to_be_bytes()[..]].concat();
        head.into_iter().chain(bytes_of(&self.program)).chain(bytes_of(&self.preview)).collect()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        if kind != HEARD {
            return None;
        }
        let (slot, both) = rest.split_first_chunk()?;
        let mut program = frames_of(both)?;
        if !program.len().is_multiple_of(2) {
            return None;
        }
        let preview = program.split_off(program.len() / 2);
        Some(Self { slot: i64::from_be_bytes(*slot), program, preview })
    }
}

/// Where the engine puts what there is to hear. It has a receiver for each who listens, and putting never waits.
pub type Sounds = broadcast::Sender<Arc<Heard>>;

pub fn sounds() -> Sounds {
    broadcast::channel(WAIT).0
}

/// Gives it to everybody who connects, for as long as the connection lasts.
pub async fn serve(socket: UnixListener, sounds: Sounds) -> Infallible {
    loop {
        let to = accept(&socket, "streamer-server").await;
        tokio::spawn(give(to, sounds.subscribe()));
    }
}

async fn give(mut to: UnixStream, mut sounds: broadcast::Receiver<Arc<Heard>>) {
    let why = loop {
        let heard = match sounds.recv().await {
            Ok(heard) => heard,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        match timeout(TAKES, say(&mut to, &*heard)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => break e.to_string(),
            Err(_) => break "it takes nothing any more".into(),
        }
    };
    info!("streamer-server does not listen any more: {why}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_heard_as_it_was_said() {
        for frames in [0, 1, 1600] {
            let sound = |level: f32| (0..frames).map(|n| [level, n as f32]).collect::<Vec<_>>();
            let heard = Heard { slot: -5, program: sound(0.5), preview: sound(-0.25) };
            let bytes = heard.to_bytes();
            assert_eq!(Heard::from_bytes(bytes[0], &bytes[1..]), Some(heard));
        }
    }

    #[test]
    fn what_is_no_slot_is_refused() {
        let slot = [0; 8];
        assert_eq!(Heard::from_bytes(2, &slot), None);
        for wrong in [&slot[..7], &[slot; 2].concat(), &[0; 8 + 12]] {
            assert_eq!(Heard::from_bytes(HEARD, wrong), None, "{} bytes", wrong.len());
        }
    }
}
