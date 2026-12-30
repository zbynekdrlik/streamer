//! The way to `streamer-out`, with one that does what the test wants.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use st_beside::reel::{Answer, Message, Room, Told as Now, offer};
use st_beside::{hear, say};
use st_send::{Packet, Picture, Queue, Sound};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

const CONFIG: [u8; 2] = [0x11, 0x90];
const SOON: Duration = Duration::from_secs(5);
const FREE: u64 = 5_000_000_000;

fn picture(slot: i64, is_key: bool) -> Packet {
    Packet::Picture(Picture { slot, is_key, data: vec![slot as u8; 3] })
}

fn begin(run: u64) -> Message {
    Message::Begin { run, config: CONFIG.into() }
}

type Told = Arc<Mutex<Vec<(u64, Option<String>)>>>;

struct Rig {
    wanted: watch::Sender<Option<u64>>,
    free: watch::Sender<u64>,
    queue: Arc<Queue>,
    told: Told,
    /// How much can still be recorded.
    left: Arc<Mutex<Vec<Option<Room>>>>,
    finished: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
    path: PathBuf,
    _folder: TempDir,
}

impl Rig {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("out.sock");
        let socket = UnixListener::bind(&path).unwrap();
        let ((wanted, wants), (free, stays)) = (watch::channel(None), watch::channel(FREE));
        let (queue, told) = (Arc::<Queue>::default(), Told::default());
        let left = Arc::<Mutex<Vec<Option<Room>>>>::default();
        let finished = Arc::<Mutex<Vec<String>>>::default();
        let task = tokio::spawn({
            let (queue, told, left) = (Arc::clone(&queue), Arc::clone(&told), Arc::clone(&left));
            let finished = Arc::clone(&finished);
            async move {
                let tell = |now| match now {
                    Now::File(run, file) => told.lock().unwrap().push((run, file)),
                    Now::Room(room) => left.lock().unwrap().push(room),
                    Now::Finished(path) => finished.lock().unwrap().push(path),
                };
                offer(socket, &CONFIG, &queue, wants, stays, tell).await;
            }
        });
        Self { wanted, free, queue, told, left, finished, task, path, _folder: folder }
    }

    /// It hears first how much of the disk stays free.
    async fn out(&self) -> UnixStream {
        let mut out = UnixStream::connect(&self.path).await.unwrap();
        assert_eq!(next(&mut out).await, Some(Message::Free(*self.free.borrow())));
        out
    }

    fn want(&self, run: Option<u64>) {
        self.wanted.send(run).unwrap();
    }

    /// Until a key picture is asked for.
    async fn opened(&self) {
        while !self.queue.wants_key() {
            sleep(Duration::from_millis(1)).await;
        }
    }

    /// More than it keeps. Without a recording none of it waits for anybody.
    fn nobody_is_missed(&self) {
        let before = self.queue.left_out();
        (0..200).for_each(|slot| self.queue.put(picture(slot, true)));
        assert_eq!(self.queue.left_out(), before, "it is kept for nobody");
    }

    /// Until so much was said.
    async fn told(&self, much: usize) -> Vec<(u64, Option<String>)> {
        for _ in 0..500 {
            if self.told.lock().unwrap().len() >= much {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
        self.told.lock().unwrap().clone()
    }
}

async fn writes(out: &mut UnixStream, run: u64, name: &str) {
    say(out, &Answer::File { run, name: Some(name.into()) }).await.unwrap();
}

async fn next(out: &mut UnixStream) -> Option<Message> {
    timeout(SOON, hear(out)).await.expect("nothing is said").unwrap()
}

#[tokio::test]
async fn a_recording_begins_with_a_key_picture_and_ends() {
    let rig = Rig::new();
    let mut out = rig.out().await;
    rig.queue.put(picture(1, true));
    rig.want(Some(7));
    assert_eq!(next(&mut out).await, Some(begin(7)));
    rig.opened().await;
    let sound = Packet::Sound(Sound { at: -5, data: vec![9; 4] });
    for packet in [picture(2, false), sound.clone(), picture(3, true), picture(4, false)] {
        rig.queue.put(packet);
    }
    for packet in [sound, picture(3, true), picture(4, false)] {
        assert_eq!(next(&mut out).await, Some(Message::Packet(packet)));
    }
    say(&mut out, &Answer::File { run: 7, name: Some("a ž.mkv".into()) }).await.unwrap();
    say(&mut out, &Answer::File { run: 7, name: None }).await.unwrap();
    assert_eq!(rig.told(2).await, [(7, Some("a ž.mkv".into())), (7, None)]);

    // What waited until the end belongs to it.
    (5..7).for_each(|slot| rig.queue.put(picture(slot, false)));
    rig.want(None);
    for slot in 5..7 {
        assert_eq!(next(&mut out).await, Some(Message::Packet(picture(slot, false))));
    }
    assert_eq!(next(&mut out).await, Some(Message::End));
    assert!(!rig.queue.wants_key());
    rig.nobody_is_missed();
    // One after the other, without a pause between them.
    rig.want(Some(8));
    assert_eq!(next(&mut out).await, Some(begin(8)));
    rig.want(Some(9));
    assert_eq!([next(&mut out).await, next(&mut out).await], [Some(Message::End), Some(begin(9))]);

    drop(rig.wanted);
    assert_eq!([next(&mut out).await, next(&mut out).await], [Some(Message::End), None]);
    timeout(SOON, rig.task).await.expect("it goes on").unwrap();
}

#[tokio::test]
async fn how_much_stays_free_is_said_at_once() {
    let rig = Rig::new();
    let mut out = rig.out().await;
    rig.free.send(1).unwrap();
    assert_eq!(next(&mut out).await, Some(Message::Free(1)));
    rig.want(Some(7));
    assert_eq!(next(&mut out).await, Some(begin(7)));
    rig.opened().await;
    // Also in the middle of a recording, which goes on.
    rig.free.send(u64::MAX).unwrap();
    assert_eq!(next(&mut out).await, Some(Message::Free(u64::MAX)));
    rig.queue.put(picture(1, true));
    assert_eq!(next(&mut out).await, Some(Message::Packet(picture(1, true))));
    drop(out);
    drop(rig.out().await);
}

#[tokio::test(start_paused = true)]
async fn whoever_comes_again_goes_on_with_the_recording() {
    let rig = Rig::new();
    rig.want(Some(1));
    for _ in 0..2 {
        let mut out = rig.out().await;
        assert_eq!(next(&mut out).await, Some(begin(1)));
        rig.opened().await;
        rig.queue.put(picture(5, true));
        assert_eq!(next(&mut out).await, Some(Message::Packet(picture(5, true))));
    }
    // Whoever says something wrong has to begin anew as well.
    let mut out = rig.out().await;
    assert_eq!(next(&mut out).await, Some(begin(1)));
    out.write_all(&[0, 0, 0, 1, 99]).await.unwrap();
    assert_eq!(next(&mut out).await, None);
    assert_eq!(rig.told(0).await, []);
}

/// Each new one has to begin with a key picture, and too many of them spoil the broadcast.
#[tokio::test(start_paused = true)]
async fn whoever_ends_again_and_again_waits_for_the_next_time() {
    let rig = Rig::new();
    rig.want(Some(1));
    let began = Instant::now();
    for _ in 0..5 {
        let mut out = rig.out().await;
        assert_eq!(next(&mut out).await, Some(begin(1)));
        rig.opened().await;
        drop(out);
        sleep(Duration::from_millis(20)).await;
        rig.nobody_is_missed();
    }
    assert!(began.elapsed() >= Duration::from_secs(4), "{:?}", began.elapsed());
}

/// It takes everything, and nothing comes out of it.
#[tokio::test(start_paused = true)]
async fn it_is_said_when_no_file_is_named() {
    let rig = Rig::new();
    let mut out = rig.out().await;
    rig.want(Some(1));
    sleep(Duration::from_millis(4900)).await;
    assert_eq!(rig.told(0).await, []);
    sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.told(0).await, [(1, None)]);
    writes(&mut out, 1, "a").await;
    assert_eq!(rig.told(2).await[1..], [(1, Some("a".into()))]);
    // The next one has the same time.
    rig.want(Some(2));
    sleep(Duration::from_millis(5100)).await;
    assert_eq!(rig.told(0).await[2..], [(2, None)]);
    // A late word about the one before it says nothing of this one.
    writes(&mut out, 1, "a").await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.told(0).await.len(), 3);
    // Without a recording nothing is to be written.
    rig.want(None);
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.told(0).await.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn it_is_said_when_whoever_writes_ends_again_and_again() {
    let rig = Rig::new();
    rig.want(Some(1));
    let mut out = rig.out().await;
    writes(&mut out, 1, "a").await;
    assert_eq!(rig.told(1).await, [(1, Some("a".into()))]);
    sleep(Duration::from_secs(60)).await;
    drop(out);
    for _ in 0..10 {
        sleep(Duration::from_secs(2)).await;
        let _out = rig.out().await;
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(rig.told(0).await[1..], [(1, None)], "it is said once");

    // One that names a file each time writes only pieces.
    for name in ["b", "c"] {
        let mut out = rig.out().await;
        writes(&mut out, 1, name).await;
        sleep(Duration::from_secs(2)).await;
        drop(out);
        sleep(Duration::from_secs(1)).await;
    }
    let files = ["b", "c"].map(|name| [(1, Some(name.into())), (1, None)]);
    assert_eq!(rig.told(0).await[2..], files.concat());

    // It was well for some time, so whoever comes again soon does not count.
    let mut out = rig.out().await;
    writes(&mut out, 1, "d").await;
    sleep(Duration::from_secs(6)).await;
    drop(out);
    sleep(Duration::from_secs(4)).await;
    let mut out = rig.out().await;
    writes(&mut out, 1, "e").await;
    assert_eq!(rig.told(8).await[6..], [(1, Some("d".into())), (1, Some("e".into()))]);
}

#[tokio::test(start_paused = true)]
async fn it_is_said_when_nobody_writes() {
    let rig = Rig::new();
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.told(0).await, [], "nobody wants it");
    rig.want(Some(1));
    sleep(Duration::from_millis(4900)).await;
    assert_eq!(rig.told(0).await, []);
    sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.told(0).await, [(1, None)]);
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.told(0).await.len(), 1, "it is said once");
    rig.want(None);
    sleep(Duration::from_secs(60)).await;
    rig.want(Some(2));
    sleep(Duration::from_millis(5100)).await;
    assert_eq!(rig.told(0).await, [(1, None), (2, None)]);
    drop(rig.wanted);
    timeout(SOON, rig.task).await.expect("it goes on").unwrap();
}

#[tokio::test(start_paused = true)]
async fn whoever_takes_nothing_is_let_go() {
    let rig = Rig::new();
    let mut stuck = rig.out().await;
    rig.want(Some(1));
    writes(&mut stuck, 1, "a").await;
    // A picture that finds no room in the socket.
    rig.opened().await;
    rig.queue.put(Packet::Picture(Picture { slot: 1, is_key: true, data: vec![1; 4 << 20] }));
    sleep(Duration::from_secs(9)).await;
    assert_eq!(rig.told(0).await.len(), 1);
    sleep(Duration::from_secs(7)).await;
    assert_eq!(rig.told(0).await[1..], [(1, None)], "ten seconds, and five until somebody else comes");
    drop(stuck);
    let mut out = rig.out().await;
    assert_eq!(next(&mut out).await, Some(begin(1)));
}

#[tokio::test]
async fn it_is_known_how_much_fits_while_somebody_is_there() {
    let rig = Rig::new();
    let mut out = rig.out().await;
    let room = |left| Room { left, free: Some(left + 1), file: Some(9) };
    for left in [5, 4] {
        say(&mut out, &Answer::Room(room(left))).await.unwrap();
    }
    drop(out);
    let is_told = async {
        while rig.left.lock().unwrap().len() < 3 {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(SOON, is_told).await.expect("it is not said");
    assert_eq!(*rig.left.lock().unwrap(), [Some(room(5)), Some(room(4)), None]);
    assert_eq!(rig.told(0).await, [], "nobody wants a recording");
}

#[tokio::test]
async fn a_file_is_complete_after_the_recording() {
    let rig = Rig::new();
    let mut out = rig.out().await;
    say(&mut out, &Answer::Finished("/disk/a ž.mkv".into())).await.unwrap();
    let is_told = async {
        while rig.finished.lock().unwrap().is_empty() {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(SOON, is_told).await.expect("it is not said");
    assert_eq!(*rig.finished.lock().unwrap(), ["/disk/a ž.mkv"]);
}

/// It reads nothing while it ends its last file, so the engine stands in the middle of a picture then.
#[tokio::test]
async fn its_last_word_is_heard_in_the_middle_of_a_picture() {
    // Which of the two the engine sees first is chance.
    for _ in 0..20 {
        let rig = Rig::new();
        let mut out = rig.out().await;
        rig.want(Some(1));
        rig.opened().await;
        rig.queue.put(Packet::Picture(Picture { slot: 1, is_key: true, data: vec![1; 4 << 20] }));
        sleep(Duration::from_millis(10)).await;
        say(&mut out, &Answer::Finished("/disk/a.mkv".into())).await.unwrap();
        drop(out);
        let is_told = async {
            while rig.finished.lock().unwrap().is_empty() {
                sleep(Duration::from_millis(1)).await;
            }
        };
        timeout(Duration::from_secs(1), is_told).await.expect("it is lost");
    }
}
