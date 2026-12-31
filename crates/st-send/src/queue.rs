use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;

use crate::Packet;

/// So many pictures may wait, and so many packets with the sound: some two seconds. Whoever takes nothing for longer has
/// no connection any more.
const PICTURES: usize = 60;
const PACKETS: usize = 200;

/// With no more pictures than this in it, there is room for a key picture and for those after it.
const ROOM: usize = PICTURES / 2;

/// Between the encoders and the connection. Putting something in never waits.
#[derive(Default)]
pub struct Queue {
    line: Mutex<Line>,
    came: Notify,
}

#[derive(Default)]
struct Line {
    state: State,
    packets: VecDeque<Packet>,
    pictures: usize,
    is_key_wanted: bool,
    counted: Counted,
}

/// It goes on over all connections.
#[derive(Clone, Copy, Default)]
struct Counted {
    /// Pictures that a connection did not get.
    left_out: u64,
    /// Bytes that were taken out of the queue.
    taken: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    /// There is no connection.
    #[default]
    Closed,
    /// It waits for its first key picture.
    Begins,
    Goes,
    /// A picture was left out, so those up to the next key picture would only be damaged.
    Broken,
    /// The same, and a key picture is wanted. The encoder needs a moment for it.
    Mends,
}

impl Line {
    /// Whether the packet may stand in the line. A picture is counted.
    fn takes(&mut self, packet: &Packet) -> bool {
        let Packet::Picture(picture) = packet else { return self.packets.len() < PACKETS };
        let is_taken = self.pictures < PICTURES && (picture.is_key || self.state == State::Goes);
        if is_taken {
            self.state = State::Goes;
            self.pictures += 1;
        } else if self.state != State::Begins {
            if self.state != State::Mends {
                self.is_key_wanted = self.pictures <= ROOM;
                self.state = if self.is_key_wanted { State::Mends } else { State::Broken };
            }
            self.counted.left_out += 1;
        }
        is_taken
    }
}

impl Queue {
    /// There is a connection now. It gets only what comes from now on, beginning with a key picture.
    pub fn open(&self) {
        let mut line = self.line();
        let counted = line.counted;
        *line = Line { state: State::Begins, is_key_wanted: true, counted, ..Line::default() };
    }

    /// Nothing is wanted any more. Gives what still waits: when the connection is gone, it is of no use to the next one.
    pub fn close(&self) -> VecDeque<Packet> {
        let mut line = self.line();
        let counted = line.counted;
        std::mem::replace(&mut *line, Line { counted, ..Line::default() }).packets
    }

    /// Whether the next picture has to be a key picture. To be asked before each picture; it says so once.
    pub fn wants_key(&self) -> bool {
        std::mem::take(&mut self.line().is_key_wanted)
    }

    /// The pictures that a connection did not get because it was too slow.
    pub fn left_out(&self) -> u64 {
        self.line().counted.left_out
    }

    /// How many pictures wait for the connection.
    pub fn waiting(&self) -> usize {
        self.line().pictures
    }

    /// The bytes that all connections together have got.
    pub fn taken(&self) -> u64 {
        self.line().counted.taken
    }

    pub fn put(&self, packet: Packet) {
        let mut line = self.line();
        if line.state != State::Closed && line.takes(&packet) {
            line.packets.push_back(packet);
            drop(line);
            self.came.notify_one();
        }
    }

    /// The next packet, as soon as there is one. For one taker.
    pub async fn take(&self) -> Packet {
        loop {
            let packet = {
                let mut line = self.line();
                let packet = line.packets.pop_front();
                line.pictures -= usize::from(matches!(packet, Some(Packet::Picture(_))));
                line.counted.taken += packet.as_ref().map_or(0, Packet::length);
                packet
            };
            match packet {
                Some(packet) => return packet,
                None => self.came.notified().await,
            }
        }
    }

    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
