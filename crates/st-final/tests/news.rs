//! What comes from the engine over its socket, and from a server that gives a broadcast back.

#[path = "../../st-send/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use common::Server;
use st_beside::written::{Run, Written, writings};
use st_final::{News, of_engine, of_restreamer};
use st_send::{Kind, Packet, Picture, Sound, Tag};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(10);

/// The next thing that came.
async fn next(news: &Receiver<News>) -> News {
    let next = async {
        loop {
            if let Ok(news) = news.try_recv() {
                return news;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, next).await.expect("nothing comes")
}

fn picture(slot: i64) -> Packet {
    Packet::Picture(Picture { slot, is_key: true, data: vec![0, 0, 0, 1, 0x65, 7] })
}

#[tokio::test]
async fn it_hears_every_engine_and_which_broadcast_it_wants() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("written");
    let (tell, news) = channel();
    let (asks, mut asked) = watch::channel(None);
    let follows = socket.clone();
    tokio::spawn(async move { of_engine(&follows, &asks, &tell).await });
    let run = |number| Some(Run { number, to: "rtmp://here:1/live/x".into() });
    for first in [1, 5] {
        let live = writings();
        let listener = UnixListener::bind(&socket).unwrap();
        let engine = tokio::spawn(st_beside::serve(listener, "packets", live.clone()));
        assert_eq!(next(&news).await, News::Engine);
        while live.receiver_count() == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        for (n, run) in (first..).zip([None, run(3), run(3), run(4)]) {
            let is_new = *asked.borrow_and_update() != run;
            let written = Written { run: run.clone(), packet: picture(n) };
            live.send(Arc::new(written.clone())).unwrap();
            assert_eq!(next(&news).await, News::Written(written));
            assert_eq!(asked.has_changed().unwrap(), is_new, "{first}, {n}");
            assert_eq!(*asked.borrow_and_update(), run);
        }
        // It ends, and the next one is at the same place.
        engine.abort();
        drop(live);
        std::fs::remove_file(&socket).unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_stays_away_wants_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("written");
    let (tell, _news) = channel();
    let (asks, mut asked) = watch::channel(None);
    let follows = socket.clone();
    tokio::spawn(async move { of_engine(&follows, &asks, &tell).await });
    let live = writings();
    let engine =
        tokio::spawn(st_beside::serve(UnixListener::bind(&socket).unwrap(), "packets", live.clone()));
    while live.receiver_count() == 0 {
        sleep(Duration::from_millis(5)).await;
    }
    let run = Some(Run { number: 3, to: "rtmp://here:1/live/x".into() });
    live.send(Arc::new(Written { run: run.clone(), packet: picture(1) })).unwrap();
    asked.changed().await.unwrap();
    assert_eq!(*asked.borrow_and_update(), run);
    engine.abort();
    drop(live);
    std::fs::remove_file(&socket).unwrap();
    // It may only have begun anew.
    assert!(timeout(Duration::from_secs(4), asked.changed()).await.is_err());
    timeout(SOON, asked.changed()).await.expect("it is wanted for ever").unwrap();
    assert_eq!(*asked.borrow_and_update(), None);
}

#[tokio::test]
async fn a_broadcast_is_taken_back_for_as_long_as_it_is_wanted() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to: Arc<str> = format!("rtmp://{}/live/stream-test", listener.local_addr().unwrap()).into();
    let (asks, asked) = watch::channel(None);
    let (tell, news) = channel();
    let follows = tokio::spawn(async move { of_restreamer(asked, &tell).await });
    assert!(timeout(Duration::from_millis(200), listener.accept()).await.is_err(), "nothing is wanted");
    let gives = async || {
        let mut server = Server::greeted(&listener).await;
        server.accept("live").await;
        server.accept("live/stream-test back").await;
        server
    };
    let sound = |ms| Tag { kind: Kind::Sound, ms, body: vec![0xaf, 1, 7, 7] };
    let heard = |ms: i64| Packet::Sound(Sound { at: ms * 48, data: vec![7, 7] });
    let mut server = None;
    // The same broadcast again after the connection is lost, and then another one. Restreamer has nothing of it at first.
    for number in [1, 1, 2] {
        drop(server.take());
        asks.send_replace(Some(Run { number, to: Arc::clone(&to) }));
        drop(timeout(SOON, listener.accept()).await.expect("nobody asks").unwrap());
        let mut gives = timeout(SOON, gives()).await.expect("nobody asks again");
        for ms in [0, 1000, 5000] {
            gives.give(&sound(ms)).await;
        }
        assert_eq!(next(&news).await, News::Begins(number));
        for ms in [0, 1000, 5000] {
            assert_eq!(next(&news).await, News::Came(number, heard(ms)));
        }
        server = Some(gives);
    }
    // It is over, and the connection too.
    asks.send_replace(None);
    assert_eq!(server.unwrap().next(|_| Some(())).await, None);
    assert!(timeout(Duration::from_millis(300), listener.accept()).await.is_err(), "nobody asks any more");
    drop(asks);
    timeout(SOON, follows).await.expect("it goes on for nobody").unwrap();
}

#[tokio::test]
async fn a_server_that_gives_nothing_is_asked_again() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to = format!("rtmp://{}/live/stream-test", listener.local_addr().unwrap()).into();
    let (_asks, asked) = watch::channel(Some(Run { number: 1, to }));
    let (tell, news) = channel();
    tokio::spawn(async move { of_restreamer(asked, &tell).await });
    // It takes the connection and then says nothing any more.
    let (_silent, _) = timeout(SOON, listener.accept()).await.unwrap().unwrap();
    timeout(SOON, listener.accept()).await.expect("it waits for ever").unwrap();
    assert!(news.try_recv().is_err());
}
