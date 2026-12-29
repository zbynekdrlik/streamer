//! What the engine says, and what is in the files then.

mod common;

use std::io::{self, Error, ErrorKind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use common::{Played, SIZE, assert_shows, files, read};
use recording_file::{Begun, Folder, Target};
use st_beside::reel::{Answer, Message};
use st_out::{Disk, Writer};
use st_send::Packet;

const GB: u64 = 1_000_000_000;

fn begin(played: &Played, run: u64) -> Message {
    Message::Begin { run, config: played.config() }
}

/// What is said to all of it.
fn write(writer: &mut Writer<impl Disk>, packets: Vec<Packet>, now: Instant) -> Vec<Answer> {
    packets.into_iter().filter_map(|packet| writer.hear(Message::Packet(packet), now)).collect()
}

#[test]
fn a_recording_is_one_file_with_all_of_it() {
    let folder = tempfile::tempdir().unwrap();
    let (mut writer, now) = (Writer::new(Folder::new(folder.path()), 0, SIZE), Instant::now());
    let mut played = Played::new();
    assert!(write(&mut writer, played.slots(3, 1), now).is_empty(), "nobody wants a recording");
    assert_eq!(writer.hear(begin(&played, 7), now), None);
    // It begins with a key picture.
    let before: Vec<_> = (0..4).flat_map(|_| played.next(false)).collect();
    assert!(write(&mut writer, before, now).is_empty());
    let answers = write(&mut writer, played.slots(90, 40), now);
    assert_eq!(writer.hear(Message::End, now), None);
    assert!(write(&mut writer, played.slots(3, 1), now).is_empty(), "it is over");
    writer.close();

    let [file] = &files(folder.path())[..] else { panic!("one file") };
    let name = file.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(answers, [Answer { run: 7, file: Some(name) }]);
    let read = read(file);
    assert!(read.has_index);
    assert_shows(&read, 7, 97);
    // Pieces of 1024 samples. The first ones are from before the picture.
    let apart = read.sound.windows(2).map(|two| two[1] - two[0]);
    assert!(apart.clone().all(|ms| (21..=22).contains(&ms)), "{read:?}");
    assert!(read.sound[0] < 22 && read.sound.len() >= 138, "{read:?}");
}

/// The engine gives the sound of some slots before their pictures, and also when no picture comes at all.
#[test]
fn sound_that_comes_first_is_in_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let (mut writer, now) = (Writer::new(Folder::new(folder.path()), 0, SIZE), Instant::now());
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    let is_sound = |packet: &Packet| matches!(packet, Packet::Sound(_));
    let lonely = played.slots(200, 200).into_iter().filter(is_sound).collect();
    assert!(write(&mut writer, lonely, now).is_empty());
    let (sound, pictures): (Vec<_>, Vec<_>) = played.slots(20, 20).into_iter().partition(is_sound);
    let pieces = sound.len();
    assert!(write(&mut writer, sound, now).is_empty());
    assert_eq!(write(&mut writer, pictures, now).len(), 1);
    writer.close();
    let read = read(&files(folder.path())[0]);
    assert_shows(&read, 200, 220);
    assert!(read.sound[0] < 22 && (pieces - 2..=pieces + 2).contains(&read.sound.len()), "{read:?}");
}

#[test]
fn a_folder_says_how_much_is_left() {
    let folder = tempfile::tempdir().unwrap();
    assert!(Disk::left(&Folder::new(folder.path())).unwrap() > 1_000_000);
    assert!(Disk::left(&Folder::new(folder.path().join("none"))).is_err());
}

/// A disk that does what the test wants.
#[derive(Clone)]
struct Mine {
    folder: Folder,
    begun: Arc<AtomicUsize>,
    left: Arc<AtomicU64>,
    is_broken: Arc<AtomicBool>,
    /// Nothing is written into the first file while somebody has it.
    stands: Arc<Mutex<()>>,
}

/// With its number.
struct File(Begun, Mine, usize);

impl Target for File {
    fn put(&self, bytes: &[u8], at: u64) -> io::Result<()> {
        let _stands = (self.2 == 0).then(|| self.1.stands.lock().unwrap());
        match self.1.is_broken.load(Ordering::Relaxed) {
            true => Err(Error::from(ErrorKind::StorageFull)),
            false => self.0.put(bytes, at),
        }
    }

    fn make_sure(&self) -> io::Result<()> {
        self.0.make_sure()
    }
}

impl Disk for Mine {
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)> {
        let number = self.begun.fetch_add(1, Ordering::Relaxed);
        let (file, name) = Disk::begin(&self.folder, start_ns)?;
        Ok((Box::new(File(file, self.clone(), number)), name))
    }

    fn left(&self) -> io::Result<u64> {
        Ok(self.left.load(Ordering::Relaxed))
    }
}

impl Mine {
    fn new(folder: &tempfile::TempDir) -> Self {
        Self {
            folder: Folder::new(folder.path()),
            begun: Arc::default(),
            left: Arc::new(AtomicU64::new(100 * GB)),
            is_broken: Arc::default(),
            stands: Arc::default(),
        }
    }
}

fn says(answers: &[Answer]) -> Vec<bool> {
    answers.iter().map(|answer| answer.file.is_some()).collect()
}

#[test]
fn after_an_error_it_goes_on_with_another_file() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), 5 * GB, SIZE), Instant::now());
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    assert_eq!(says(&write(&mut writer, played.slots(40, 40), now)), [true]);

    disk.is_broken.store(true, Ordering::Relaxed);
    let mut answers = Vec::new();
    while answers.is_empty() {
        assert!(now.elapsed() < Duration::from_secs(20), "it does not notice");
        answers.extend(write(&mut writer, played.slots(5, 5), now));
        sleep(Duration::from_millis(5));
    }
    assert_eq!(says(&answers), [false]);
    disk.is_broken.store(false, Ordering::Relaxed);
    let soon = now + Duration::from_millis(9900);
    assert!(write(&mut writer, played.slots(5, 1), soon).is_empty());
    assert_eq!(disk.begun.load(Ordering::Relaxed), 1, "not with each key picture");

    let later = now + Duration::from_secs(10);
    let not_key = played.next(false);
    assert!(write(&mut writer, not_key, later).is_empty());
    assert_eq!(says(&write(&mut writer, played.slots(30, 30), later)), [true]);
    writer.close();
    let second = read(&files(folder.path())[1]);
    assert!(second.has_index && second.pictures.len() == 30, "{second:?}");
}

#[test]
fn the_disk_is_not_filled() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), 5 * GB, SIZE), Instant::now());
    let mut played = Played::new();
    let left = |bytes| disk.left.store(bytes, Ordering::Relaxed);
    left(5 * GB - 1);
    writer.hear(begin(&played, 1), now);
    assert_eq!(says(&write(&mut writer, played.slots(5, 5), now)), [false]);
    assert!(files(folder.path()).is_empty());

    // Not at once again when there is a little more.
    let mut at = now + Duration::from_secs(10);
    left(5 * GB);
    assert_eq!(says(&write(&mut writer, played.slots(5, 5), at)), [false]);
    left(6 * GB);
    at += Duration::from_secs(10);
    assert_eq!(says(&write(&mut writer, played.slots(35, 35), at)), [true]);
    left(5 * GB);
    assert!(write(&mut writer, played.slots(30, 40), at).is_empty());
    left(5 * GB - 1);
    assert_eq!(says(&write(&mut writer, played.slots(30, 40), at)), [false]);
    writer.close();
    let [file] = &files(folder.path())[..] else { panic!("one file") };
    let read = read(file);
    assert!(read.has_index, "what was written until then is whole");
    assert!((65..=95).contains(&read.pictures.len()), "{} pictures", read.pictures.len());
}

#[test]
fn a_recording_does_not_wait_for_the_end_of_the_last_one() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), 0, SIZE), Instant::now());
    let mut played = Played::new();
    let (stood, stands) = mpsc::channel();
    let (goes, go) = mpsc::channel();
    let slow = thread::spawn({
        let disk = disk.clone();
        move || {
            let _stands = disk.stands.lock().unwrap();
            stood.send(()).unwrap();
            go.recv().unwrap();
            sleep(Duration::from_millis(300));
        }
    });
    stands.recv().unwrap();
    for run in 1..=2 {
        writer.hear(begin(&played, run), now);
        let [answer] = &write(&mut writer, played.slots(40, 40), now)[..] else { panic!("one answer") };
        assert_eq!((answer.run, answer.file.is_some()), (run, true));
    }
    // The second one is whole long before the first.
    writer.end();
    sleep(Duration::from_millis(100));
    goes.send(()).unwrap();
    writer.close();
    assert!(slow.is_finished(), "it did not wait for the first one");
    let files = files(folder.path());
    assert_eq!(files.len(), 2);
    for (n, file) in (0..).zip(&files) {
        let read = read(file);
        assert!(read.has_index);
        assert_shows(&read, 40 * n, 40 * (n + 1));
    }
}
