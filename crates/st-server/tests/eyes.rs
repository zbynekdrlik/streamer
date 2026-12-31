//! The live picture on its way from the program beside the engine to a page.

use std::net::SocketAddr;
use std::path::Path;
use std::thread;
use std::time::Duration;

use axum::Router;
use futures_util::StreamExt;
use st_api::VIEW;
use st_server::{Ears, Engine, Eyes, Identity, Pulse};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::{Error, Message as Frame};
use wstack_state::Link;
use wstack_view::message::{Codec, Message, PictureHead, State};
use wstack_view::socket::Server;
use wstack_view::unix_ns;

async fn server(eyes: Eyes, folder: &Path) -> SocketAddr {
    let nobody = |name: &str| folder.join(name);
    let engine = Engine {
        link: Link::to(nobody("engine")),
        ears: Ears::to(nobody("sounds")),
        eyes,
        ndi: None,
        pulse: Pulse::here(([127, 0, 0, 1], 1).into()),
    };
    let router = st_server::router("1", Identity::named("x"), engine, Router::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    address
}

/// What a page hears until something is as it should be.
async fn heard(address: SocketAddr, mut is_it: impl FnMut(Message<'_>) -> bool) {
    let (mut page, _) = connect_async(format!("ws://{address}/api/v1/view")).await.unwrap();
    let hears = async {
        loop {
            let said = page.next().await.expect("it ended").unwrap();
            if let Frame::Binary(said) = said
                && is_it(Message::decode(&said).unwrap())
            {
                return;
            }
        }
    };
    timeout(Duration::from_secs(10), hears).await.expect("it does not come");
}

#[tokio::test]
async fn a_page_gets_the_picture_as_it_was_given() {
    const PICTURE: &[u8] = &[0, 0, 0, 1, 0x65, 1, 2, 3];
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("view");
    let program = Server::bind(&socket, None).unwrap();
    let [width, height] = [VIEW.0, VIEW.1].map(|side| side as u16);
    let gives = thread::spawn(move || {
        let client = program.accept().unwrap();
        client.send(&Message::Status(State::Live, ""));
        let mut number = 0;
        while !client.gone() {
            number += 1;
            let now = unix_ns();
            let head = PictureHead {
                key: true,
                codec: Codec::H264,
                width,
                height,
                number,
                grid_ns: now,
                encoded_ns: now,
            };
            client.send(&Message::Picture(head, PICTURE));
            thread::sleep(Duration::from_millis(10));
        }
    });
    let address = server(Eyes::to(&socket), folder.path()).await;
    heard(address, |said| match said {
        Message::Picture(head, picture) => {
            assert_eq!((head.width, head.height, picture), (width, height, PICTURE));
            true
        }
        _ => false,
    })
    .await;
    // Nobody watches any more, so the program may rest.
    let rests = tokio::task::spawn_blocking(|| gives.join().unwrap());
    timeout(Duration::from_secs(10), rests).await.expect("it is not let go").unwrap();
}

#[tokio::test]
async fn a_page_hears_that_there_is_no_picture() {
    let folder = tempfile::tempdir().unwrap();
    let address = server(Eyes::shut(), folder.path()).await;
    heard(address, |said| matches!(said, Message::Status(State::Off, _))).await;
    let address = server(Eyes::to(&folder.path().join("view")), folder.path()).await;
    heard(address, |said| matches!(said, Message::Status(State::NoProgram, _))).await;
}

#[tokio::test]
async fn a_foreign_page_does_not_get_it() {
    let folder = tempfile::tempdir().unwrap();
    let address = server(Eyes::shut(), folder.path()).await;
    let asks = |origin: &str| {
        let ask = tokio_tungstenite::tungstenite::http::Request::builder()
            .uri(format!("ws://{address}/api/v1/view"))
            .header("host", address.to_string())
            .header("origin", origin)
            .header("connection", "Upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        connect_async(ask.body(()).unwrap())
    };
    assert!(asks(&format!("http://{address}")).await.is_ok());
    let Err(Error::Http(no)) = asks("https://example.com").await else { panic!("it is let in") };
    assert_eq!(no.status(), 403);
}
