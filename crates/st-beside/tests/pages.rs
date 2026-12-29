//! The way from `streamer-pages`, which this test plays.

use std::path::PathBuf;
use std::time::Duration;

use st_beside::pages::{Message, Page, serve};
use st_beside::say;
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(9);
const LIVES: Message = Message::Lives { works: [true, false] };

struct Rig {
    heard: mpsc::UnboundedReceiver<Option<Message>>,
    path: PathBuf,
    _folder: TempDir,
}

impl Rig {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pages.sock");
        let socket = UnixListener::bind(&path).unwrap();
        let (tell, heard) = mpsc::unbounded_channel();
        tokio::spawn(serve(socket, move |message| tell.send(message).unwrap()));
        Self { heard, path, _folder: folder }
    }

    async fn pages(&self) -> UnixStream {
        UnixStream::connect(&self.path).await.unwrap()
    }

    async fn next(&mut self) -> Option<Message> {
        timeout(SOON, self.heard.recv()).await.expect("nothing is heard").unwrap()
    }
}

#[tokio::test]
async fn the_pages_are_heard_and_can_come_again() {
    let mut rig = Rig::new();
    let mut pages = rig.pages().await;
    let picture = Message::Picture { page: Page::Pre, at_ns: 5, planes: vec![7; 4 << 20] };
    let sound = Message::Sound { page: Page::Post, at_ns: 6, frames: vec![[0.5; 2]; 480] };
    for message in [picture, sound] {
        say(&mut pages, &message).await.unwrap();
        assert_eq!(rig.next().await, Some(message));
    }
    drop(pages);
    assert_eq!(rig.next().await, None);

    let mut pages = rig.pages().await;
    say(&mut pages, &LIVES).await.unwrap();
    assert_eq!(rig.next().await, Some(LIVES));
    // One that says something wrong has to begin anew.
    pages.write_all(&[0, 0, 0, 1, 99]).await.unwrap();
    assert_eq!(rig.next().await, None);
}

#[tokio::test(start_paused = true)]
async fn whoever_says_nothing_is_let_go() {
    let mut rig = Rig::new();
    let mut pages = rig.pages().await;
    for _ in 0..3 {
        sleep(Duration::from_millis(4900)).await;
        say(&mut pages, &LIVES).await.unwrap();
        assert_eq!(rig.next().await, Some(LIVES));
    }
    sleep(Duration::from_millis(4900)).await;
    assert!(rig.heard.is_empty());
    sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.next().await, None);
}
