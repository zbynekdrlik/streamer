//! Alone in its program, because the log belongs to all of it.

use std::io::{Result, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use st_beside::back::backs;
use st_beside::serve;
use st_beside::sound::{Heard, Sounds, sounds};
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use tokio::net::{TcpListener, UnixListener};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::connect_async;
use wstack_state::Link;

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

    async fn has(&self, words: &str, wanted: usize) {
        let waits = async {
            while self.count(words) < wanted {
                sleep(Duration::from_millis(10)).await;
            }
        };
        assert!(timeout(Duration::from_secs(8), waits).await.is_ok(), "{words}: {}", self.count(words));
    }
}

async fn plays(sounds: Sounds) {
    for slot in 0..=i64::MAX {
        let _ = sounds.send(Arc::new(Heard {
            slot,
            program: vec![[0.5; 2]; 1600],
            preview: vec![[0.0; 2]; 1600],
        }));
        sleep(Duration::from_millis(33)).await;
    }
}

#[tokio::test]
async fn it_is_told_once_that_the_sound_comes_and_that_it_does_not() {
    const COMES: &str = "there is sound for the pages";
    const MISSING: &str = "there is no sound for the pages";
    let log = Log::default();
    let to = log.clone();
    tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).init();
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("sounds.sock");
    let link = Link::to(folder.path().join("no-engine.sock"));
    let engine = Engine {
        link,
        ears: Ears::to(socket.clone()),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::here(&backs()),
        pulse: Pulse::here(([127, 0, 0, 1], 1).into()),
    };
    let router = st_server::router("1", Identity::named("x"), engine, Router::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    let _page = connect_async(format!("ws://{address}/api/v1/levels")).await.unwrap();

    for turn in 1..=2 {
        log.has(MISSING, turn).await;
        // It is tried each second.
        sleep(Duration::from_millis(2500)).await;
        assert_eq!((log.count(MISSING), log.count(COMES)), (turn, turn - 1));
        let _ = std::fs::remove_file(&socket);
        let (theirs, to_all) = (UnixListener::bind(&socket).unwrap(), sounds());
        let gives = tokio::spawn(plays(to_all.clone()));
        let serves = tokio::spawn(async move { match serve(theirs, "sound", to_all).await {} });
        log.has(COMES, turn).await;
        sleep(Duration::from_millis(300)).await;
        assert_eq!((log.count(MISSING), log.count(COMES)), (turn, turn));
        for task in [gives, serves] {
            task.abort();
            let _ = task.await;
        }
    }
}
