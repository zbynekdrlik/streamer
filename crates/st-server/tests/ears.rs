//! The sound out of the engine and of the output that comes back, from other processes, which come and go.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use futures_util::StreamExt;
use st_beside::back::{Back, Comes, backs};
use st_beside::sound::{Heard, sounds};
use st_beside::{Live, Said, serve};
use st_server::{Ears, Eyes, Identity, Pulse, Returns};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::task::JoinHandle;
use tokio::time::{interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wstack_state::Link;

const SOON: Duration = Duration::from_secs(8);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Somebody in another process. It gives a slot as often as the real one.
struct Beside<T> {
    live: Live<T>,
    tasks: [JoinHandle<()>; 2],
}

/// The engine is as loud as this in each of the two, and the output otherwise when it comes back.
fn engine(folder: &Path) -> Beside<Heard> {
    Beside::start(&folder.join("sounds.sock"), sounds(), |slot| Heard {
        slot,
        program: vec![[0.5; 2]; 1600],
        preview: vec![[0.25; 2]; 1600],
    })
}

fn output(folder: &Path, comes: Comes) -> Beside<Back> {
    Beside::start(&folder.join("back.sock"), backs(), move |_| {
        let sound = if comes == Comes::No { vec![] } else { vec![[0.125; 2]; 1600] };
        Back { comes, sound, ..Back::default() }
    })
}

const PROGRAM: &str = r#""program":{"peakDb":[-18.1,-18.1]"#;
const PREVIEW: &str = r#""preview":{"peakDb":[-12.0,-12.0]"#;

impl<T: Said + Send + Sync + 'static> Beside<T> {
    fn start(socket: &Path, live: Live<T>, makes: impl Fn(i64) -> T + Send + 'static) -> Self {
        let _ = std::fs::remove_file(socket);
        let socket = UnixListener::bind(socket).unwrap();
        let (to_all, gives) = (live.clone(), live.clone());
        let serves = tokio::spawn(async move { match serve(socket, "sound", to_all).await {} });
        let gives = tokio::spawn(async move {
            let mut slots = interval(Duration::from_micros(33_333));
            for slot in 0..=i64::MAX {
                slots.tick().await;
                let _ = gives.send(Arc::new(makes(slot)));
            }
        });
        Self { live, tasks: [serves, gives] }
    }

    async fn is_heard_by(&self, wanted: usize) {
        let waits = async {
            while self.live.receiver_count() != wanted {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let is_so = timeout(SOON, waits).await.is_ok();
        assert!(is_so, "{} and not {wanted}", self.live.receiver_count());
    }

    /// Its connections end with the last sender.
    async fn end(self) {
        for task in self.tasks {
            task.abort();
            let _ = task.await;
        }
    }
}

async fn server(folder: &Path) -> SocketAddr {
    let engine = st_server::Engine {
        link: Link::to(folder.join("no-engine.sock")),
        ears: Ears::to(folder.join("sounds.sock")),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::to(folder.join("back.sock")),
        pulse: Pulse::here(([127, 0, 0, 1], 1).into()),
    };
    let router = st_server::router("1", Identity::named("x"), engine, Router::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    address
}

async fn open(address: SocketAddr, path: &str) -> Socket {
    connect_async(format!("ws://{address}/api/v1/{path}")).await.unwrap().0
}

async fn until(socket: &mut Socket, what: &str, is_it: impl Fn(&Message) -> bool) {
    let waits = async { while !is_it(&socket.next().await.unwrap().unwrap()) {} };
    timeout(SOON, waits).await.unwrap_or_else(|_| panic!("{what}"));
}

fn says(message: &Message, words: &str) -> bool {
    matches!(message, Message::Text(text) if text.contains(words))
}

fn is_nothing(message: &Message) -> bool {
    matches!(message, Message::Text(text) if *text == "{}")
}

#[tokio::test]
async fn the_engine_comes_and_goes_and_is_asked_only_while_somebody_listens() {
    let folder = tempfile::tempdir().unwrap();
    let address = server(folder.path()).await;
    let (mut levels, mut listens) = (open(address, "levels").await, open(address, "listen/preview").await);
    until(&mut levels, "no levels", is_nothing).await;
    until(&mut listens, "why there is no sound", |it| says(it, "Zvuk neprichádza")).await;

    for _ in 0..2 {
        let engine = engine(folder.path());
        until(&mut levels, "levels", |it| says(it, PREVIEW) && !says(it, "program")).await;
        until(&mut listens, "sound", |it| matches!(it, Message::Binary(_))).await;
        engine.is_heard_by(1).await;
        engine.end().await;
        until(&mut levels, "it is away", is_nothing).await;
        until(&mut listens, "why it is away", |it| says(it, "Zvuk neprichádza")).await;
    }

    let engine = engine(folder.path());
    until(&mut levels, "levels again", |it| says(it, "peakDb")).await;
    levels.close(None).await.unwrap();
    until(&mut listens, "sound again", |it| matches!(it, Message::Binary(_))).await;
    engine.is_heard_by(1).await;
    drop(listens);
    engine.is_heard_by(0).await;
    let mut later = open(address, "levels").await;
    until(&mut later, "levels for a later one", |it| says(it, "peakDb")).await;
}

/// The engine says how loud it made it, and that is not what a viewer hears.
#[tokio::test]
async fn what_goes_out_is_heard_as_it_comes_back() {
    let folder = tempfile::tempdir().unwrap();
    let address = server(folder.path()).await;
    let (mut levels, mut listens) = (open(address, "levels").await, open(address, "listen/program").await);
    let _engine = engine(folder.path());
    until(&mut levels, "only the preview", |it| says(it, PREVIEW) && !says(it, "program")).await;
    until(&mut listens, "why there is no sound", |it| says(it, "Zvuk výstupu sa nevracia")).await;
    for _ in 0..2 {
        let back = output(folder.path(), Comes::FromRestreamer);
        until(&mut levels, "both", |it| says(it, PROGRAM) && says(it, PREVIEW)).await;
        until(&mut listens, "sound", |it| matches!(it, Message::Binary(_))).await;
        back.end().await;
        until(&mut levels, "the preview again", |it| says(it, PREVIEW) && !says(it, "program")).await;
        until(&mut listens, "why it is away", |it| says(it, "Zvuk výstupu sa nevracia")).await;
    }
    // The program is there, and nothing comes back.
    let _back = output(folder.path(), Comes::No);
    for _ in 0..2 {
        until(&mut listens, "why there is none", |it| says(it, "Zvuk výstupu sa nevracia")).await;
    }
    until(&mut levels, "only the preview", |it| says(it, PREVIEW) && !says(it, "program")).await;
}

#[tokio::test]
async fn whoever_listens_to_one_of_them_only_gets_it() {
    let folder = tempfile::tempdir().unwrap();
    let address = server(folder.path()).await;
    let (_engine, _output) = (engine(folder.path()), output(folder.path(), Comes::FromEngine));
    for path in ["listen/preview", "listen/program"] {
        let mut listens = open(address, path).await;
        for _ in 0..20 {
            until(&mut listens, path, |it| matches!(it, Message::Binary(_))).await;
        }
    }
}
