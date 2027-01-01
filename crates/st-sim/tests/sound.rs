//! Levels and listening as a page has them, over the network. The simulator plays a tone for each source.

mod common;

use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{post, pretend};
use futures_util::{SinkExt, StreamExt};
use opus::{Channels, Decoder};
use serde_json::json;
use st_api::{Level, Levels, Settings};
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wstack_listen::untimed;

const SOON: Duration = Duration::from_secs(8);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn simulator() -> SocketAddr {
    let setup = Setup {
        version: "1".into(),
        box_name: "stream-test".into(),
        settings: Settings {
            fade_ms: 200,
            pre: "http://a/pre".into(),
            post: "http://a/post".into(),
            ..Settings::default()
        },
        people: vec!["companion".into()],
    };
    let simulator = st_sim::start(setup, None).unwrap();
    let engine = Engine {
        link: simulator.link,
        ears: Ears::here(simulator.sounds),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::here(&simulator.backs),
        pulse: Pulse::pretended(simulator.computer),
    };
    let beside = st_sim::control(simulator.pretend, simulator.pages);
    let router = st_server::router("1", Identity::named("stream-test"), engine, beside);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    address
}

async fn open(address: SocketAddr, path: &str) -> Socket {
    connect_async(format!("ws://{address}/api/v1/{path}")).await.unwrap().0
}

/// Waits for levels like these.
async fn until(socket: &mut Socket, what: &str, is_so: impl Fn(Level, Level) -> bool) {
    let mut last = Levels::default();
    let wait = async {
        while !last.program.zip(last.preview).is_some_and(|(program, preview)| is_so(program, preview)) {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                last = serde_json::from_str(&text).unwrap();
            }
        }
    };
    let is_in_time = timeout(SOON, wait).await.is_ok();
    assert!(is_in_time, "{what}: {last:?}");
}

/// How many times a second the tone swings that is heard next, of a quarter of a second.
async fn hertz(socket: &mut Socket) -> usize {
    let mut decoder = Decoder::new(48_000, Channels::Stereo).unwrap();
    let mut left = Vec::new();
    while left.len() < 14_400 {
        let message = timeout(SOON, socket.next()).await.expect("nothing to hear").unwrap().unwrap();
        let Message::Binary(packet) = message else { continue };
        // The pictures have the time of the same clock.
        let (at, packet) = untimed(&packet).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        assert!((now.as_millis() as i64 - at / 1_000_000).abs() < 1000, "{at}");
        let mut samples = vec![0.0; 2 * 960];
        assert_eq!(decoder.decode_float(packet, &mut samples, false).unwrap(), 960);
        left.extend(samples.iter().step_by(2).copied());
    }
    let last = &left[left.len() - 12_000..];
    4 * last.windows(2).filter(|two| two[0] <= 0.0 && two[1] > 0.0).count()
}

#[tokio::test]
async fn a_page_sees_how_loud_both_are() {
    let address = simulator().await;
    let mut page = open(address, "levels").await;
    // The highest of the tone of PRE is -18.4 dB, and that of POST -14.0.
    let is_high = |level: Level, db: f64| (level.peak_db[0] - db).abs() < 0.5;
    until(&mut page, "PRE and POST", |program, preview| is_high(program, -18.4) && is_high(preview, -14.0))
        .await;
    until(&mut page, "the right side is quieter", |program, _| {
        (program.peak_db[0] - program.peak_db[1] - 3.1).abs() < 0.3
    })
    .await;
    let loud = |level: Level| level.lufs.is_some_and(|lufs| (-40.0..-14.0).contains(&lufs));
    until(&mut page, "loudness", |program, preview| loud(program) && loud(preview)).await;
    assert_eq!(post(address, "/program", json!({"source": "post", "kind": "cut"})).await.0, 200);
    until(&mut page, "the other way round", |program, preview| {
        is_high(program, -14.0) && preview.peak_db[0] < -18.0
    })
    .await;
    assert_eq!(pretend(address, "/sim/sources/post/signal", json!({"signal": "off"})).await, 204);
    until(&mut page, "silence", |program, _| program.peak_db == [Level::BOTTOM_DB; 2]).await;
}

#[tokio::test]
async fn people_listen_to_what_goes_out_or_to_the_preview() {
    let address = simulator().await;
    let (mut program, mut preview) =
        (open(address, "listen/program").await, open(address, "listen/preview").await);
    let near = |heard: usize, right: usize| heard.abs_diff(right) <= 8;
    let heard = (hertz(&mut program).await, hertz(&mut preview).await);
    assert!(near(heard.0, 220) && near(heard.1, 330), "{heard:?}");
    // It says at least once a second that it is there, also over a connection that is only listened to.
    let ping = async { while !matches!(program.next().await, Some(Ok(Message::Ping(_)))) {} };
    timeout(SOON, ping).await.expect("no ping");
    preview.close(None).await.unwrap();
    let end = async {
        while let Some(message) = preview.next().await {
            assert!(!matches!(message, Err(Error::Io(_))), "{message:?}");
        }
    };
    timeout(SOON, end).await.expect("it does not end");
}

/// A page only listens. Whoever says a lot is sent away.
#[tokio::test]
async fn whoever_talks_is_let_go() {
    let address = simulator().await;
    let mut page = open(address, "levels").await;
    page.send(Message::text("a".repeat(100_000))).await.unwrap();
    let end = async { while let Some(Ok(_)) = page.next().await {} };
    timeout(SOON, end).await.expect("it is still there");
}
