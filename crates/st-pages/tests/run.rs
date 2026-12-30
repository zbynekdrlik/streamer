//! What the engine gets, which is the real side of it here.

use std::path::PathBuf;
use std::time::Duration;

use st_beside::pages::{Message, Page, Wants, serve};
use st_pages::{News, run};
use st_picture::{Size, of_a_page};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

struct Engine {
    wants: watch::Sender<Wants>,
    heard: UnboundedReceiver<Option<Message>>,
    serves: JoinHandle<()>,
}

impl Engine {
    fn start(path: &PathBuf) -> Self {
        let _ = std::fs::remove_file(path);
        let socket = UnixListener::bind(path).unwrap();
        let ((tell, heard), (wants, wanted)) = (unbounded_channel(), watch::channel(Wants::default()));
        let serves = tokio::spawn(async move {
            serve(socket, wanted, move |message| drop(tell.send(message))).await;
        });
        Self { wants, heard, serves }
    }

    /// The next one that is no sign of life.
    async fn next(&mut self) -> Message {
        loop {
            match self.message().await {
                Message::Lives { .. } => {}
                other => return other,
            }
        }
    }

    async fn message(&mut self) -> Message {
        let next = timeout(Duration::from_secs(9), self.heard.recv()).await;
        next.expect("nothing is said").unwrap().expect("the pages are gone")
    }

    /// Until this is said of both pages.
    async fn hears_that(&mut self, works: [bool; 2]) {
        while self.message().await != (Message::Lives { works }) {}
    }
}

fn size() -> Size {
    Size::new(4, 2).unwrap()
}

fn draw(news: &News, page: Page, at_ns: i64, grey: u8) -> Message {
    let bgra = [grey; 32];
    news.draw(page, at_ns, size(), &bgra, Instant::now()).unwrap();
    Message::Picture { page, at_ns, planes: of_a_page(size(), &bgra).unwrap() }
}

#[tokio::test]
async fn the_engine_hears_everything_and_a_new_one_how_both_look() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("pages.sock");
    let news = News::default();
    let (at, told) = (path.clone(), news.clone());
    tokio::spawn(async move { run(&at, &told, |_, _| {}).await });
    // The engine comes after the pages.
    let pre = draw(&news, Page::Pre, 1, 50);
    sleep(Duration::from_millis(300)).await;
    let mut engine = Engine::start(&path);
    assert_eq!(engine.message().await, Message::Lives { works: [true, false] });
    assert_eq!(engine.next().await, pre);
    let frames = vec![[0.5, -0.5]; 480];
    news.play(Page::Post, 2, &frames);
    assert_eq!(engine.next().await, Message::Sound { page: Page::Post, at_ns: 2, frames });
    // Nobody knows how long ago the first one was on a busy computer.
    let pre = draw(&news, Page::Pre, 4, 70);
    assert_eq!(engine.next().await, pre);
    // That it works is known before one sees it.
    let post = draw(&news, Page::Post, 3, 90);
    engine.hears_that([true, true]).await;
    assert_eq!(engine.next().await, post);
    // Nobody draws them any more.
    engine.hears_that([false, false]).await;

    // It dies, and the next one is there at once.
    engine.serves.abort();
    let _ = engine.serves.await;
    let mut engine = Engine::start(&path);
    assert_eq!(engine.next().await, pre);
    assert_eq!(engine.next().await, post);
}

#[tokio::test]
async fn a_page_is_loaded_anew_only_when_it_is_asked_for() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("pages.sock");
    let (tell, mut heard) = unbounded_channel();
    let at = path.clone();
    let wants = move |addresses, again| tell.send((addresses, again)).unwrap();
    tokio::spawn(async move { run(&at, &News::default(), wants).await });
    let mut next = async || timeout(Duration::from_secs(9), heard.recv()).await.unwrap().unwrap();
    let addresses = |pre: &str| [pre.to_owned(), "http://b/".to_owned()];

    let engine = Engine::start(&path);
    assert_eq!(next().await, (addresses("").map(|_| String::new()), [false; 2]));
    let said = [
        ("http://a/", [0, 0], [false, false]),
        ("http://a/", [0, 1], [false, true]),
        ("http://c/", [0, 1], [false, false]),
        ("http://c/", [7, 2], [true, true]),
    ];
    for (pre, reloads, again) in said {
        engine.wants.send(Wants { addresses: addresses(pre), reloads }).unwrap();
        assert_eq!(next().await, (addresses(pre), again));
    }
    // One that was started again counts from the beginning.
    engine.serves.abort();
    let _ = engine.serves.await;
    let engine = Engine::start(&path);
    assert_eq!(next().await.1, [false; 2]);
    engine.wants.send(Wants { addresses: addresses("http://c/"), reloads: [1, 0] }).unwrap();
    assert_eq!(next().await, (addresses("http://c/"), [true, false]));
}
