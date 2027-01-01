use std::sync::Arc;

use st_beside::written::{Run, Writings, Written, writings};
use st_send::{Packet, Queue};
use tokio::sync::watch;

/// Where all that is encoded goes. A copy leads to the same places.
#[derive(Clone)]
pub struct Packets {
    /// To restreamer, and into the recording.
    pub(crate) queues: [Arc<Queue>; 2],
    /// To whoever shows what goes out.
    pub(crate) writings: Writings,
    /// The number of the broadcast that is wanted, or none, and where it goes.
    pub(crate) wanted: watch::Receiver<Option<u64>>,
    pub(crate) to: Arc<str>,
}

/// Nobody else takes anything, and nothing is broadcast.
impl From<[Arc<Queue>; 2]> for Packets {
    fn from(queues: [Arc<Queue>; 2]) -> Self {
        Self { queues, writings: writings(), wanted: watch::channel(None).1, to: "".into() }
    }
}

impl Packets {
    /// It waits for nobody.
    pub fn put(&self, packet: Packet) {
        if self.writings.receiver_count() != 0 {
            let run = *self.wanted.borrow();
            let run = run.map(|number| Run { number, to: Arc::clone(&self.to) });
            // The last one may have left just now.
            let _ = self.writings.send(Arc::new(Written { run, packet: packet.clone() }));
        }
        let [air, reel] = &self.queues;
        reel.put(packet.clone());
        air.put(packet);
    }
}
