//! The sound out of an engine in another process, which comes and goes.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use futures_util::StreamExt;
use st_beside::serve;
use st_beside::sound::{Heard, Sounds, sounds};
use st_server::{Ears, Eyes, Identity, Pulse};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::task::JoinHandle;
use tokio::time::{interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wstack_state::Link;

const SOON: Duration = Duration::from_secs(8);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Gives a slot as often as the real one, both sides as loud as this.
struct Engine {
    sounds: Sounds,
    tasks: [JoinHandle<()>; 2],
}

impl Engine {
    fn start(socket: &Path) -> Self {
        let _ = std::fs::remove_file(socket);
        let socket = UnixListener::bind(socket).unwrap();
        let sounds = sounds();
        let (to_all, gives) = (sounds.clone(), sounds.clone());
        let serves = tokio::spawn(async move { match serve(socket, "sound", to_all).await {} });
        let gives = tokio::spawn(async move {
            let mut slots = interval(Duration::from_micros(33_333));
            for slot in 0..=i64::MAX {
                slots.tick().await;
                let heard = Heard { slot, program: vec![[0.5; 2]; 1600], preview: vec![[0.0; 2]; 1600] };
                let _ = gives.send(Arc::new(heard));
            }
        });
        Self { sounds, tasks: [serves, gives] }
    }

    async fn is_heard_by(&self, wanted: usize) {
        let waits = async {
            while self.sounds.receiver_count() != wanted {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let is_so = timeout(SOON, waits).await.is_ok();
        assert!(is_so, "{} and not {wanted}", self.sounds.receiver_count());
    }

    /// Its connections end with the last sender.
    async fn end(self) {
        for task in self.tasks {
            task.abort();
            let _ = task.await;
        }
    }
}

async fn server(socket: &Path) -> SocketAddr {
    let link = Link::to(socket.with_file_name("no-engine.sock"));
    let engine = st_server::Engine {
        link,
        ears: Ears::to(socket.to_owned()),
        eyes: Eyes::shut(),
        ndi: None,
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

#[tokio::test]
async fn the_engine_comes_and_goes_and_is_asked_only_while_somebody_listens() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("sounds.sock");
    let address = server(&socket).await;
    let (mut levels, mut listens) = (open(address, "levels").await, open(address, "listen/program").await);
    until(&mut levels, "no levels", |it| matches!(it, Message::Text(text) if *text == "{}")).await;
    until(&mut listens, "why there is no sound", |it| says(it, "Zvuk neprichádza")).await;

    for _ in 0..2 {
        let engine = Engine::start(&socket);
        until(&mut levels, "levels", |it| says(it, r#""program":{"peakDb":[-6.0,-6.0]"#)).await;
        until(&mut listens, "sound", |it| matches!(it, Message::Binary(_))).await;
        engine.is_heard_by(1).await;
        engine.end().await;
        until(&mut levels, "it is away", |it| matches!(it, Message::Text(text) if *text == "{}")).await;
        until(&mut listens, "why it is away", |it| says(it, "Zvuk neprichádza")).await;
    }

    let engine = Engine::start(&socket);
    until(&mut levels, "levels again", |it| says(it, "peakDb")).await;
    levels.close(None).await.unwrap();
    until(&mut listens, "sound again", |it| matches!(it, Message::Binary(_))).await;
    engine.is_heard_by(1).await;
    drop(listens);
    engine.is_heard_by(0).await;
    let mut later = open(address, "levels").await;
    until(&mut later, "levels for a later one", |it| says(it, "peakDb")).await;
}

#[tokio::test]
async fn whoever_listens_to_one_of_them_only_gets_it() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("sounds.sock");
    let address = server(&socket).await;
    let _engine = Engine::start(&socket);
    for path in ["listen/preview", "listen/program"] {
        let mut listens = open(address, path).await;
        for _ in 0..20 {
            until(&mut listens, path, |it| matches!(it, Message::Binary(_))).await;
        }
    }
}
