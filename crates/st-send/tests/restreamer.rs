//! The connection over RTMP, with a server on this computer. With restreamer's own intake it is tested in
//! `crates/st-intake`.

mod common;

use std::time::Duration;

use common::{Server, packet};
use rml_rtmp::sessions::ServerSessionEvent as Event;
use rml_rtmp::time::RtmpTimestamp;
use st_send::{Connection, Kind, Playing, Publishing, Restreamer, Tag, Target};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(5);

async fn listening() -> (TcpListener, Restreamer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("rtmp://{}/live/stream-test", listener.local_addr().unwrap());
    (listener, url.parse().unwrap())
}

/// Both ends of a connection over which something can be sent.
async fn connected() -> (Publishing, Server) {
    let (listener, restreamer) = listening().await;
    let both = async { tokio::join!(restreamer.connect(), Server::of(&listener)) };
    let (connection, server) = timeout(SOON, both).await.unwrap();
    (connection.unwrap(), server)
}

fn tag(kind: Kind, ms: u32, body: Vec<u8>) -> Tag {
    Tag { kind, ms, body }
}

/// Why there is no connection.
async fn refused(restreamer: &Restreamer) -> String {
    match timeout(SOON, restreamer.connect()).await.expect("it still waits") {
        Ok(_) => panic!("there is a connection"),
        Err(e) => e.to_string(),
    }
}

#[tokio::test]
async fn each_tag_arrives_as_it_is() {
    let (mut connection, mut server) = connected().await;
    // Also one that is larger than what goes over the line in one piece, and times over 4 hours and 40 minutes, from
    // where on RTMP writes them in another way.
    let long = (0..300_000).map(|n| (n * 7 % 251) as u8).collect::<Vec<_>>();
    let tags = [
        tag(Kind::Picture, 0, vec![0x17, 0, 0, 0, 0]),
        tag(Kind::Sound, 0, vec![0xaf, 0, 0x11, 0x90]),
        tag(Kind::Picture, 33, long.clone()),
        tag(Kind::Sound, 21, vec![0xaf, 1, 7]),
        tag(Kind::Picture, 16_777_200, long.clone()),
        tag(Kind::Picture, 16_777_233, long.clone()),
        tag(Kind::Sound, 16_777_240, vec![0xaf, 1, 8]),
        tag(Kind::Picture, 90_000_000, long),
        tag(Kind::Sound, 90_000_011, vec![0xaf, 1, 9]),
    ];
    let sent = tags.clone();
    let sends = tokio::spawn(async move {
        for tag in &sent {
            connection.send(tag).await.unwrap();
        }
        connection
    });
    for expected in &tags {
        let next = server.tag().await.unwrap();
        assert!(
            next == *expected,
            "{:?} at {} and not {:?} at {}",
            next.kind,
            next.ms,
            expected.kind,
            expected.ms
        );
    }
    // When it is let go of, the server hears it at once.
    drop(sends.await.unwrap());
    assert_eq!(server.next(|_| Some(())).await, None);
}

/// Both ends of a connection over which the broadcast comes back.
async fn played() -> (Playing, Server) {
    let (listener, restreamer) = listening().await;
    let serves = async {
        let mut server = Server::greeted(&listener).await;
        server.accept("live").await;
        server.accept("live/stream-test back").await;
        server
    };
    let (playing, server) = timeout(SOON, async { tokio::join!(restreamer.play(), serves) }).await.unwrap();
    (playing.unwrap(), server)
}

#[tokio::test]
async fn the_broadcast_comes_back_as_it_is() {
    let (mut playing, mut server) = played().await;
    let long = (0..300_000).map(|n| (n * 7 % 251) as u8).collect::<Vec<_>>();
    let tags = [
        tag(Kind::Picture, 0, vec![0x17, 0, 0, 0, 0]),
        tag(Kind::Sound, 0, vec![0xaf, 0, 0x11, 0x90]),
        tag(Kind::Picture, 33, long.clone()),
        tag(Kind::Sound, 21, vec![0xaf, 1, 7]),
        tag(Kind::Picture, 90_000_000, long),
        tag(Kind::Sound, 90_000_011, vec![0xaf, 1, 9]),
    ];
    let gives = async {
        for tag in &tags {
            server.give(tag).await;
        }
    };
    let takes = async {
        for expected in &tags {
            let next = timeout(SOON, playing.next()).await.expect("nothing comes").unwrap();
            assert!(next == *expected, "{:?} at {}", next.kind, next.ms);
        }
    };
    tokio::join!(gives, takes);
    // Nothing comes while there is nothing, and then it is over.
    assert!(timeout(Duration::from_millis(50), playing.next()).await.is_err());
    drop(server);
    let over = timeout(SOON, playing.next()).await.expect("it still waits");
    assert_eq!(over.unwrap_err().to_string(), "it was closed");
}

/// The first pictures can come together with the yes.
#[tokio::test]
async fn what_comes_with_the_yes_is_not_lost() {
    let (listener, restreamer) = listening().await;
    let first = tag(Kind::Picture, 7, vec![0x17, 1, 2]);
    let serves = async {
        let mut server = Server::greeted(&listener).await;
        server.accept("live").await;
        let number = server.asked("live/stream-test back").await;
        let yes = server.session.accept_request(number).unwrap();
        let body = first.body.clone().into();
        let given = server.session.send_video_data(1, body, RtmpTimestamp::new(7), false).unwrap();
        let yes = yes.into_iter().filter_map(packet).flatten();
        let piece: Vec<_> = yes.chain(given.bytes).collect();
        server.stream.write_all(&piece).await.unwrap();
        server
    };
    let (playing, _server) = tokio::join!(restreamer.play(), serves);
    assert_eq!(timeout(SOON, playing.unwrap().next()).await.unwrap().unwrap(), first);
}

#[tokio::test]
async fn it_answers_while_it_sends() {
    let (mut connection, mut server) = connected().await;
    let (ping, asked) = server.session.send_ping_request().unwrap();
    server.stream.write_all(&ping.bytes).await.unwrap();
    let sends = async {
        for n in 0..1000 {
            connection.send(&tag(Kind::Sound, n * 21, vec![0xaf, 1])).await.unwrap();
            sleep(Duration::from_millis(5)).await;
        }
    };
    let answer = server.next(|event| match event {
        Event::PingResponseReceived { timestamp } => Some(*timestamp),
        _ => None,
    });
    let answer = tokio::select! { answer = answer => answer, () = sends => None };
    assert_eq!(answer, Some(asked));
}

#[tokio::test]
async fn a_closed_connection_is_noticed_at_the_next_tag() {
    let (mut connection, server) = connected().await;
    drop(server);
    sleep(Duration::from_millis(100)).await;
    let sent = connection.send(&tag(Kind::Sound, 0, vec![0xaf, 1])).await;
    assert_eq!(sent.unwrap_err().to_string(), "it was closed");
}

#[tokio::test]
async fn it_says_why_there_is_no_connection() {
    // Nobody is there at all.
    let (listener, restreamer) = listening().await;
    drop(listener);
    assert!(refused(&restreamer).await.contains("refused"));

    let (listener, restreamer) = listening().await;
    let closes = async { drop(listener.accept().await.unwrap()) };
    let (why, ()) = tokio::join!(refused(&restreamer), closes);
    assert!(why == "it was closed" || why.contains("reset"), "{why}");
}

/// A word of AMF, as RTMP has it in its commands.
fn word(word: &str) -> Vec<u8> {
    [&(word.len() as u16).to_be_bytes(), word.as_bytes()].concat()
}

#[tokio::test]
async fn it_says_what_the_server_refuses() {
    let (listener, restreamer) = listening().await;
    let refuses = async {
        let mut server = Server::greeted(&listener).await;
        server.refuse("live", "the service is off").await;
        server
    };
    let (why, _server) = tokio::join!(refused(&restreamer), refuses);
    assert_eq!(why, "restreamer refuses it: the service is off");

    let refuses = async {
        let mut server = Server::greeted(&listener).await;
        server.accept("live").await;
        server.asked("live/stream-test").await;
        // `onStatus`, the question 0, nothing, and an object with the code.
        let code = [&word("code")[..], &[2], &word("NetStream.Publish.BadName")].concat();
        let said = [&[2][..], &word("onStatus"), &[0; 9], &[5, 3], &code, &[0, 0, 9]].concat();
        let head = [5, 0, 0, 0, 0, 0, said.len() as u8, 20, 1, 0, 0, 0];
        server.stream.write_all(&[&head[..], &said].concat()).await.unwrap();
        server
    };
    let (why, _server) = tokio::join!(refused(&restreamer), refuses);
    assert_eq!(why, "restreamer refuses it: NetStream.Publish.BadName");
}

/// The library breaks down when one message begins inside of another, which RTMP allows. The engine must not.
#[tokio::test]
async fn what_the_library_cannot_read_ends_only_the_connection() {
    let (listener, restreamer) = listening().await;
    let confuses = async {
        let mut server = Server::greeted(&listener).await;
        server.asked("live").await;
        let head = |stream: u8, length: u16| {
            let [high, low] = length.to_be_bytes();
            [stream, 0, 0, 0, 0, high, low, 20, 0, 0, 0, 0]
        };
        // The server has said that it sends pieces of 4096 bytes.
        let piece = [&head(4, 5000)[..], &[0; 4096], &head(5, 10), &[0; 10]].concat();
        server.stream.write_all(&piece).await.unwrap();
        server
    };
    let (why, _server) = tokio::join!(refused(&restreamer), confuses);
    assert_eq!(why, "nobody can read what restreamer says");
}

#[test]
fn an_address_has_all_its_parts() {
    let restreamer: Restreamer = "rtmp://127.0.0.1:1234/live/stream-snv".parse().unwrap();
    assert_eq!(restreamer.address(), "127.0.0.1:1234", "and never the key");
    assert_eq!(restreamer.to_string(), "rtmp://127.0.0.1:1234/live/stream-snv");
    let wrong = [
        "127.0.0.1:1234/live/x",
        "rtmp://127.0.0.1/live/x",
        "rtmp://127.0.0.1:1234/live",
        "rtmp://127.0.0.1:1234//x",
        "rtmp://127.0.0.1:1234/live/",
        "rtmp://127.0.0.1:1234/live/x/y",
        "rtmps://127.0.0.1:1234/live/x",
        "rtmp://:1234/live/x",
        "rtmp://127.0.0.1:/live/x",
        "rtmp://127.0.0.1:0/live/x",
        "rtmp://127.0.0.1:99999/live/x",
        "rtmp://127.0.0.1:12:34/live/x",
    ];
    for url in wrong {
        assert!(url.parse::<Restreamer>().is_err(), "{url}");
    }
}
