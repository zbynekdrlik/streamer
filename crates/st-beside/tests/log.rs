//! Alone in its program, because the log belongs to all of it.

use std::io::{Result, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use st_beside::hear;
use st_beside::reel::{Message, offer};
use st_send::{Packet, Picture, Queue};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::time::sleep;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Log {
    fn count(&self, words: &str) -> usize {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap().matches(words).count()
    }
}

#[tokio::test]
async fn a_recording_with_holes_is_told_once() {
    let log = Log::default();
    let to = log.clone();
    tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).init();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.sock");
    let socket = UnixListener::bind(&path).unwrap();
    let (wanted, wants) = watch::channel(None);
    let queue = Arc::<Queue>::default();
    let theirs = Arc::clone(&queue);
    tokio::spawn(
        async move { offer(socket, &[0x11, 0x90], &theirs, wants, watch::channel(0).1, |_| {}).await },
    );
    let mut out = UnixStream::connect(path).await.unwrap();
    for (run, pictures, missing) in [(1, 3, 0), (2, 70, 10)] {
        wanted.send(Some(run)).unwrap();
        while !queue.wants_key() {
            sleep(Duration::from_millis(1)).await;
        }
        for slot in 0..pictures {
            queue.put(Packet::Picture(Picture { slot, is_key: true, data: vec![7] }));
        }
        let mut heard = 0;
        while heard < pictures - missing {
            heard += i64::from(matches!(hear(&mut out).await.unwrap(), Some(Message::Packet(_))));
        }
        wanted.send(None).unwrap();
        while hear(&mut out).await.unwrap() != Some(Message::End) {}
        assert_eq!(log.count("too slow"), usize::from(missing > 0));
        assert_eq!(log.count(&format!("recording {run} ends, {missing} pictures are missing")), 1);
    }
}
