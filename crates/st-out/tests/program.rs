//! The whole program, with this test in the place of the engine.

mod common;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Played, files, has_index, read};
use st_beside::reel::{Room, Told, offer};
use st_send::{Packet, Queue};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const SOON: Duration = Duration::from_secs(20);

struct Out(Child);

impl Out {
    fn start(folder: &Path, files: &Path) -> Self {
        let mut out = Command::new(env!("CARGO_BIN_EXE_streamer-out"));
        out.arg(folder.join("out.sock")).arg("--folder").arg(files);
        Self(out.spawn().unwrap())
    }

    /// Asks it to end, as systemd does.
    fn stop(&mut self) {
        let asked = Command::new("kill").arg(self.0.id().to_string()).status().unwrap();
        assert!(asked.success() && self.0.wait().unwrap().success());
    }
}

/// So that nothing is left of a test that fails.
impl Drop for Out {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Engine {
    played: Played,
    queue: Arc<Queue>,
    /// So many bytes of picture and sound.
    made: u64,
    wanted: watch::Sender<Option<u64>>,
    /// So many bytes of the disk stay free.
    free: watch::Sender<u64>,
    told: mpsc::UnboundedReceiver<(u64, Option<String>)>,
    /// How much can still be recorded.
    room: mpsc::UnboundedReceiver<Option<Room>>,
    /// The files that are complete.
    finished: mpsc::UnboundedReceiver<String>,
    offers: JoinHandle<()>,
}

impl Engine {
    fn start(folder: &Path) -> Self {
        let socket = folder.join("out.sock");
        let _ = std::fs::remove_file(&socket);
        let socket = UnixListener::bind(socket).unwrap();
        let (played, queue) = (Played::new(), Arc::new(Queue::default()));
        let ((wanted, wants), (tell, told)) = (watch::channel(None), mpsc::unbounded_channel());
        let (free, stays) = watch::channel(0);
        let ((left, room), (complete, finished)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        let (config, theirs) = (played.config(), Arc::clone(&queue));
        let offers = tokio::spawn(async move {
            let tell = |now| match now {
                Told::File(run, file) => drop(tell.send((run, file))),
                Told::Room(room) => drop(left.send(room)),
                Told::Finished(path) => drop(complete.send(path)),
            };
            offer(socket, &config, &theirs, wants, stays, tell).await;
        });
        Self { played, queue, made: 0, wanted, free, told, room, finished, offers }
    }

    /// Makes picture after picture until a file is begun, and gives its name.
    async fn begins(&mut self) -> String {
        for _ in 0..2000 {
            self.goes_on(1).await;
            if let Ok((_, Some(name))) = self.told.try_recv() {
                return name;
            }
        }
        panic!("no file is begun");
    }

    /// How much fits, which is said without a recording too.
    async fn hears_room(&mut self) -> Room {
        let room = timeout(SOON, self.room.recv()).await.expect("it is not said").unwrap();
        room.expect("nobody is there")
    }

    /// The next file that is complete.
    async fn hears_finished(&mut self) -> String {
        timeout(SOON, self.finished.recv()).await.expect("it is not said").unwrap()
    }

    async fn goes_on(&mut self, slots: usize) {
        for _ in 0..slots {
            let is_key = self.queue.wants_key();
            for packet in self.played.next(is_key) {
                self.made += match &packet {
                    Packet::Picture(picture) => picture.data.len(),
                    Packet::Sound(sound) => sound.data.len(),
                } as u64;
                self.queue.put(packet);
            }
            sleep(Duration::from_millis(5)).await;
        }
    }
}

fn folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// How many pictures a file has, without a hole between them, and whether it is whole.
fn shown(file: &Path) -> (usize, bool) {
    let read = read(file);
    for (n, (ms, _)) in (0..).zip(&read.pictures) {
        assert_eq!(*ms, n * 100 / 3, "{read:?}");
    }
    (read.pictures.len(), read.has_index)
}

#[tokio::test]
async fn a_recording_goes_on_after_a_crash_of_the_program() {
    let folder = folder();
    let mut engine = Engine::start(folder.path());
    let mut out = Out::start(folder.path(), folder.path());
    assert!(engine.hears_room().await.left > 1_000_000);
    engine.wanted.send(Some(1)).unwrap();
    let first = engine.begins().await;
    let first = folder.path().join(first);
    engine.goes_on(250).await;
    let made = engine.made;
    // It comes onto the disk while more is made, however slow that disk is.
    let grows = async {
        while std::fs::metadata(&first).unwrap().len() < made {
            engine.goes_on(20).await;
        }
    };
    timeout(SOON, grows).await.expect("nothing comes onto the disk");
    drop(out);
    out = Out::start(folder.path(), folder.path());
    let second = engine.begins().await;
    engine.goes_on(50).await;
    engine.wanted.send(None).unwrap();
    sleep(Duration::from_millis(200)).await;
    out.stop();
    let (pictures, has_index) = shown(&first);
    assert!(pictures > 200 && !has_index, "{pictures} pictures of the one that was cut");
    let (pictures, has_index) = shown(&folder.path().join(second));
    assert!(pictures >= 50 && has_index, "{pictures} pictures of the one after it");
}

#[tokio::test]
async fn a_file_is_whole_when_the_engine_is_gone_and_when_the_program_ends() {
    let folder = folder();
    let mut out = Out::start(folder.path(), folder.path());
    let mut names = Vec::new();
    for run in [1, 1, 2] {
        // It is started again, and wants the same or another recording.
        let mut engine = Engine::start(folder.path());
        engine.wanted.send(Some(run)).unwrap();
        names.push(engine.begins().await);
        if let [.., last, _] = &names[..] {
            // The one before was gone when it was complete.
            assert_eq!(engine.hears_finished().await, folder.path().join(last).to_str().unwrap());
        }
        engine.goes_on(40).await;
        if run == 2 {
            out.stop();
            let last = folder.path().join(&names[2]);
            assert_eq!(engine.hears_finished().await, last.to_str().unwrap(), "it ends without a word");
        }
        engine.offers.abort();
        let _ = timeout(SOON, engine.offers).await;
        let file = folder.path().join(names.last().unwrap());
        let is_whole = async {
            while !has_index(&file) {
                sleep(Duration::from_millis(50)).await;
            }
        };
        timeout(SOON, is_whole).await.expect("it waits for the next engine");
    }
    let files = files(folder.path());
    assert_eq!(files, names.iter().map(|name| folder.path().join(name)).collect::<Vec<_>>());
    for file in files {
        let (pictures, has_index) = shown(&file);
        assert!(pictures >= 40 && has_index, "{pictures} pictures, {}", file.display());
    }
}

/// Whoever sets it looks at how many hours still fit.
#[tokio::test]
async fn the_room_is_another_one_as_soon_as_more_stays_free() {
    let folder = folder();
    let mut engine = Engine::start(folder.path());
    let _out = Out::start(folder.path(), folder.path());
    while engine.hears_room().await.left == 0 {}
    engine.free.send(u64::MAX).unwrap();
    let began = Instant::now();
    while engine.hears_room().await.left != 0 {}
    // It looks every two seconds by itself, and may have looked just before.
    let first = began.elapsed();
    engine.free.send(0).unwrap();
    while engine.hears_room().await.left == 0 {}
    let second = began.elapsed() - first;
    assert!(first.min(second) < Duration::from_millis(1500), "{first:?} and {second:?}");
}

#[tokio::test]
async fn a_folder_that_is_not_there_is_said_and_not_made() {
    let folder = folder();
    let away = folder.path().join("disk");
    let _out = Out::start(folder.path(), &away);
    let mut engine = Engine::start(folder.path());
    assert_eq!(engine.hears_room().await, Room::default(), "nothing fits where there is no disk");
    engine.wanted.send(Some(3)).unwrap();
    engine.goes_on(1).await;
    let said = async {
        loop {
            engine.goes_on(1).await;
            if let Ok(said) = engine.told.try_recv() {
                break said;
            }
        }
    };
    // After five seconds the engine would say it by itself.
    let soon = Duration::from_secs(4);
    assert_eq!(timeout(soon, said).await.expect("it says nothing"), (3, None));
    assert!(!away.exists());
}
