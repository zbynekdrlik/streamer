//! The way of what goes out to whoever takes it, tried with the sound.

use std::sync::Arc;
use std::time::Duration;

use st_beside::sound::{Heard, sounds};
use st_beside::{hear, serve};
use tokio::io::AsyncReadExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(5);

fn heard(slot: i64) -> Heard {
    Heard { slot, program: vec![[slot as f32; 2]; 1600], preview: vec![[0.5, -0.5]; 1600] }
}

#[tokio::test]
async fn everybody_who_connects_hears_it_from_then_on() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sounds.sock");
    let sounds = sounds();
    tokio::spawn(serve(UnixListener::bind(&path).unwrap(), "sound", sounds.clone()));
    let listen = async |others: usize| {
        let connection = UnixStream::connect(&path).await.unwrap();
        while sounds.receiver_count() != others + 1 {
            sleep(Duration::from_millis(1)).await;
        }
        connection
    };
    let give = |slot| drop(sounds.send(Arc::new(heard(slot))));
    let next = async |connection: &mut UnixStream| {
        timeout(SOON, hear::<Heard>(connection)).await.expect("nothing to hear").unwrap()
    };
    let mut first = listen(0).await;
    give(1);
    let mut second = listen(1).await;
    give(2);
    assert_eq!([next(&mut first).await, next(&mut first).await], [Some(heard(1)), Some(heard(2))]);
    assert_eq!(next(&mut second).await, Some(heard(2)));

    // Whoever leaves is noticed with the next slot.
    drop(first);
    while sounds.receiver_count() == 2 {
        give(3);
        sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(next(&mut second).await, Some(heard(3)));
}

/// It is let go, and meanwhile the engine goes on.
#[tokio::test(start_paused = true)]
async fn whoever_takes_nothing_misses_some_and_is_let_go() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sounds.sock");
    let sounds = sounds();
    tokio::spawn(serve(UnixListener::bind(&path).unwrap(), "sound", sounds.clone()));
    let mut stuck = UnixStream::connect(&path).await.unwrap();
    while sounds.receiver_count() == 0 {
        sleep(Duration::from_millis(1)).await;
    }
    let mut slots = 0;
    while sounds.receiver_count() == 1 {
        slots += 1;
        let _ = sounds.send(Arc::new(heard(slots)));
        sleep(Duration::from_millis(33)).await;
        assert!(slots < 1000, "it is never let go");
    }
    assert!(slots > 60, "after {slots} slots");
    let mut rest = Vec::new();
    timeout(SOON, stuck.read_to_end(&mut rest)).await.expect("it is still open").unwrap();
}
