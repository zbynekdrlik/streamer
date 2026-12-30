//! Between the encoders and the connection.

use std::sync::Arc;
use std::time::Duration;

use st_send::{Packet, Picture, Queue, Sound};
use tokio::time::timeout;

fn picture(slot: i64, is_key: bool) -> Packet {
    Packet::Picture(Picture { slot, is_key, data: Vec::new() })
}

fn sound(at: i64) -> Packet {
    Packet::Sound(Sound { at, data: Vec::new() })
}

/// All that waits. A picture is its number, sound the negative one of its place.
async fn all(queue: &Queue) -> Vec<i64> {
    let mut all = Vec::new();
    while let Ok(packet) = timeout(Duration::from_millis(1), queue.take()).await {
        all.push(match packet {
            Packet::Picture(picture) => picture.slot,
            Packet::Sound(sound) => -sound.at,
        });
    }
    all
}

#[tokio::test(start_paused = true)]
async fn without_a_connection_nothing_waits() {
    let queue = Queue::default();
    queue.put(picture(1, true));
    queue.put(sound(1));
    assert!(!queue.wants_key());
    queue.open();
    assert_eq!(all(&queue).await, []);
    queue.put(picture(2, true));
    queue.close();
    queue.put(sound(2));
    assert_eq!(all(&queue).await, []);
    assert!(!queue.wants_key(), "nobody is there who wants it");
    assert_eq!(queue.left_out(), 0, "nobody missed them");
}

#[tokio::test(start_paused = true)]
async fn a_connection_begins_with_a_key_picture() {
    let queue = Queue::default();
    queue.open();
    assert_eq!([queue.wants_key(), queue.wants_key()], [true, false], "it says so once");
    for packet in [picture(1, false), sound(7), picture(2, true), picture(3, false)] {
        queue.put(packet);
    }
    assert_eq!(all(&queue).await, [-7, 2, 3], "sound can come before the picture to which it belongs");
    queue.open();
    queue.put(picture(4, false));
    assert!(queue.wants_key());
    assert_eq!(all(&queue).await, [], "the next one begins anew");
    assert_eq!(queue.left_out(), 0);
}

#[tokio::test(start_paused = true)]
async fn whoever_is_too_slow_misses_the_pictures_up_to_the_next_key_picture() {
    let queue = Queue::default();
    queue.open();
    for n in 0..61 {
        queue.put(picture(n, n == 0));
    }
    assert_eq!(queue.left_out(), 1);
    // There is room again, but the pictures that follow need the one that is missing.
    assert_eq!(queue.take().await, picture(0, true));
    queue.put(picture(61, false));
    queue.put(sound(9));
    queue.put(picture(62, true));
    queue.put(picture(63, false));
    assert_eq!(queue.left_out(), 3, "63 found no room");
    let expected: Vec<i64> = (1..60).chain([-9, 62]).collect();
    assert_eq!(all(&queue).await, expected);
    queue.put(picture(64, false));
    queue.put(picture(65, true));
    assert_eq!(all(&queue).await, [65]);
    queue.close();
    queue.open();
    assert_eq!(queue.left_out(), 4, "it is counted over all connections");
}

/// The next one that comes by itself can be two seconds away.
#[tokio::test(start_paused = true)]
async fn a_key_picture_is_wanted_as_soon_as_there_is_room_for_it() {
    let queue = Queue::default();
    queue.open();
    assert!(queue.wants_key());
    for n in 0..61 {
        queue.put(picture(n, n == 0));
    }
    assert!(!queue.wants_key(), "it would find no room");
    for n in 0..29 {
        assert_eq!(queue.take().await, picture(n, n == 0));
    }
    queue.put(picture(61, false));
    assert!(!queue.wants_key(), "and after it there would be none");
    queue.take().await;
    queue.put(picture(62, false));
    assert!(queue.wants_key());
    // It is still in the encoder.
    queue.put(picture(63, false));
    assert!(!queue.wants_key(), "once is enough");
    queue.put(picture(64, true));
    queue.put(picture(65, false));
    assert_eq!(queue.left_out(), 4);
    assert_eq!(all(&queue).await, (30..60).chain([64, 65]).collect::<Vec<_>>());
}

#[tokio::test(start_paused = true)]
async fn sound_does_not_wait_without_end() {
    let queue = Queue::default();
    queue.open();
    for n in 1..=250 {
        queue.put(sound(n));
    }
    let waiting = all(&queue).await;
    assert_eq!((waiting.len(), waiting[199]), (200, -200));
}

#[tokio::test]
async fn whoever_waits_gets_what_comes() {
    let queue = Arc::new(Queue::default());
    queue.open();
    let taker = tokio::spawn({
        let queue = Arc::clone(&queue);
        async move { [queue.take().await, queue.take().await] }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    // From a thread that knows nothing of tokio, as that of an encoder.
    let from = Arc::clone(&queue);
    std::thread::spawn(move || {
        from.put(picture(1, true));
        from.put(sound(2));
    });
    let taken = timeout(Duration::from_secs(5), taker).await.unwrap().unwrap();
    assert_eq!(taken, [picture(1, true), sound(2)]);
}

#[tokio::test(start_paused = true)]
async fn what_is_taken_is_counted_over_all_connections() {
    let queue = Queue::default();
    let picture = |length| Packet::Picture(Picture { slot: 1, is_key: true, data: vec![0; length] });
    let sound = |length| Packet::Sound(Sound { at: 1, data: vec![0; length] });
    queue.put(picture(1000));
    queue.open();
    queue.put(picture(500));
    queue.put(sound(30));
    assert_eq!(queue.taken(), 0, "it still waits");
    queue.take().await;
    assert_eq!(queue.taken(), 500);
    queue.take().await;
    queue.put(picture(7));
    queue.close();
    assert_eq!(queue.taken(), 530, "nobody took the last one");
    queue.open();
    queue.put(sound(4));
    queue.take().await;
    assert_eq!(queue.taken(), 534);
}
