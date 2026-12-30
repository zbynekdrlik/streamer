//! What the engine says, and what is in the files then.

mod common;

use std::io::{self, Error, ErrorKind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::thread::{self, JoinHandle, sleep};
use std::time::{Duration, Instant};

use common::{FIRST, Played, SIZE, assert_shows, files, read};
use recording_file::{Begun, Folder, Target};
use st_beside::reel::{Answer, Message, Room};
use st_out::{Disk, Writer};
use st_send::{Packet, Sound};

const GB: u64 = 1_000_000_000;

fn begin(played: &Played, run: u64) -> Message {
    Message::Begin { run, config: played.config() }
}

/// The number of a recording and its file.
type File = (u64, Option<String>);

fn file(answer: Answer) -> Option<File> {
    match answer {
        Answer::File { run, name } => Some((run, name)),
        Answer::Room(_) | Answer::Finished(_) => None,
    }
}

/// What is said to all of it.
fn write(writer: &mut Writer<impl Disk>, packets: Vec<Packet>, now: Instant) -> Vec<File> {
    packets.into_iter().filter_map(|packet| file(writer.hear(Message::Packet(packet), now)?)).collect()
}

/// The next word about the file, which can take a moment. The sound that asks for it is from before the recording.
fn answer(writer: &mut Writer<impl Disk>, now: Instant) -> File {
    let began = Instant::now();
    loop {
        let early = Sound { at: (FIRST - 100) * 1600, data: vec![0; 8] };
        if let Some(answer) = writer.hear(Message::Packet(Packet::Sound(early)), now).and_then(file) {
            return answer;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "it says nothing");
        sleep(Duration::from_millis(1));
    }
}

/// Writes this and gives the one word about the file, which can come meanwhile or later.
fn told(writer: &mut Writer<impl Disk>, packets: Vec<Packet>, now: Instant) -> File {
    let answers = write(writer, packets, now);
    assert!(answers.len() <= 1, "{answers:?}");
    answers.into_iter().next().unwrap_or_else(|| answer(writer, now))
}

/// The times at which a file has the sound out of these packets, when it begins with this picture.
fn heard<'a>(packets: impl IntoIterator<Item = &'a Packet>, first: i64) -> Vec<i64> {
    let sound = packets.into_iter().filter_map(|packet| match packet {
        Packet::Sound(sound) => Some((sound.at - (FIRST + first) * 1600) * 1000),
        Packet::Picture(_) => None,
    });
    sound.filter(|at| *at >= 0).map(|at| at / 48_000).collect()
}

#[test]
fn a_recording_is_one_file_with_all_of_it() {
    let folder = tempfile::tempdir().unwrap();
    let (mut writer, now) = (Writer::new(Folder::new(folder.path()), SIZE), Instant::now());
    let mut finished = writer.finished();
    let mut played = Played::new();
    assert!(write(&mut writer, played.slots(3, 1), now).is_empty(), "nobody wants a recording");
    assert_eq!(writer.hear(begin(&played, 7), now), None);
    // It begins with a key picture.
    let before: Vec<_> = (0..4).flat_map(|_| played.next(false)).collect();
    assert!(write(&mut writer, before.clone(), now).is_empty());
    let mut given = played.slots(1, 1);
    assert!(write(&mut writer, given.clone(), now).is_empty(), "nobody waits for the disk");
    // The name comes with one of these, and that one is in the file too.
    let mut answers = Vec::new();
    let mut pictures = 1;
    while answers.is_empty() {
        assert!(now.elapsed() < Duration::from_secs(20), "it says nothing");
        let packets = played.next(false);
        given.extend(packets.clone());
        pictures += 1;
        answers.extend(write(&mut writer, packets, now));
        sleep(Duration::from_millis(1));
    }
    let rest: Vec<_> = (0..89).flat_map(|n| played.next(n % 40 == 39)).collect();
    assert!(write(&mut writer, rest.clone(), now).is_empty(), "it is said once");
    given.extend(rest);
    pictures += 89;
    assert_eq!(writer.hear(Message::End, now), None);
    assert!(write(&mut writer, played.slots(3, 1), now).is_empty(), "it is over");
    writer.close();

    let [file] = &files(folder.path())[..] else { panic!("one file") };
    let name = file.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(answers, [(7, Some(name))]);
    assert_eq!(finished.try_recv(), Ok(Answer::Finished(file.to_str().unwrap().into())));
    let read = read(file);
    assert!(read.has_index);
    assert_shows(&read, 7, 7 + pictures);
    assert_eq!(read.sound, heard(before.iter().chain(&given), 7));
}

/// The engine gives the sound of some slots before their pictures, and also when no picture comes at all.
#[test]
fn sound_that_comes_first_is_in_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let (mut writer, now) = (Writer::new(Folder::new(folder.path()), SIZE), Instant::now());
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    let is_sound = |packet: &Packet| matches!(packet, Packet::Sound(_));
    let lonely = played.slots(200, 200).into_iter().filter(is_sound).collect();
    assert!(write(&mut writer, lonely, now).is_empty());
    let (sound, pictures): (Vec<_>, Vec<_>) = played.slots(80, 80).into_iter().partition(is_sound);
    assert!(write(&mut writer, sound.clone(), now).is_empty());
    write(&mut writer, pictures, now);
    writer.close();
    let read = read(&files(folder.path())[0]);
    assert_shows(&read, 200, 280);
    // Much more would fill the memory.
    assert_eq!(read.sound, heard(&sound[sound.len() - 100..], 200));
}

#[test]
fn a_folder_says_how_much_is_left() {
    let folder = tempfile::tempdir().unwrap();
    assert!(Disk::left(&Folder::new(folder.path())).unwrap() > 1_000_000);
    let here = std::env::current_dir().unwrap();
    assert_eq!(Disk::path(&Folder::new("films"), "a.mkv").unwrap(), here.join("films/a.mkv"));
    assert!(Disk::left(&Folder::new(folder.path().join("none"))).is_err());
}

/// A disk that does what the test wants.
#[derive(Clone)]
struct Mine {
    folder: Folder,
    begun: Arc<AtomicUsize>,
    /// How often it was made sure that all of it is there.
    sure: Arc<AtomicUsize>,
    left: Arc<AtomicU64>,
    is_broken: Arc<AtomicBool>,
    /// Nothing is written into the first file while somebody has it.
    stands: Arc<RwLock<()>>,
    /// While somebody has it for itself, no file is begun and nobody knows how much is left.
    waits: Arc<RwLock<()>>,
}

/// With its number.
struct Counted(Begun, Mine, usize);

impl Target for Counted {
    fn put(&self, bytes: &[u8], at: u64) -> io::Result<()> {
        let _stands = (self.2 == 0).then(|| self.1.stands.read().unwrap());
        match self.1.is_broken.load(Ordering::Relaxed) {
            true => Err(Error::from(ErrorKind::StorageFull)),
            false => self.0.put(bytes, at),
        }
    }

    fn make_sure(&self) -> io::Result<()> {
        self.1.sure.fetch_add(1, Ordering::Relaxed);
        self.0.make_sure()
    }
}

impl Disk for Mine {
    fn begin(&self, start_ns: i64) -> io::Result<(Begun, String)> {
        let number = self.begun.fetch_add(1, Ordering::Relaxed);
        let _waits = self.waits.read().unwrap();
        let (file, name) = Disk::begin(&self.folder, start_ns)?;
        Ok((Box::new(Counted(file, self.clone(), number)), name))
    }

    fn left(&self) -> io::Result<u64> {
        let _waits = self.waits.read().unwrap();
        Ok(self.left.load(Ordering::Relaxed))
    }

    fn length(&self, name: &str) -> io::Result<u64> {
        Disk::length(&self.folder, name)
    }

    fn path(&self, name: &str) -> io::Result<PathBuf> {
        Disk::path(&self.folder, name)
    }
}

impl Mine {
    fn new(folder: &tempfile::TempDir) -> Self {
        Self {
            folder: Folder::new(folder.path()),
            begun: Arc::default(),
            sure: Arc::default(),
            left: Arc::new(AtomicU64::new(100 * GB)),
            is_broken: Arc::default(),
            stands: Arc::default(),
            waits: Arc::default(),
        }
    }
}

/// Somebody else has this for a while: until it is told, and then so many ms more.
fn hold(what: &Arc<RwLock<()>>, ms: u64) -> (mpsc::Sender<()>, JoinHandle<()>) {
    let what = Arc::clone(what);
    let ((has, is_held), (goes, go)) = (mpsc::channel(), mpsc::channel());
    let holds = thread::spawn(move || {
        let _held = what.write().unwrap();
        has.send(()).unwrap();
        go.recv().unwrap();
        sleep(Duration::from_millis(ms));
    });
    is_held.recv().unwrap();
    (goes, holds)
}

/// A disk can stand for seconds just then, and nobody plays the beginning again.
#[test]
fn nothing_is_lost_while_the_disk_begins_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), SIZE), Instant::now());
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    let (goes, holds) = hold(&disk.waits, 0);
    let packets = played.slots(200, 200);
    assert!(write(&mut writer, packets.clone(), now).is_empty(), "there is no file yet");
    goes.send(()).unwrap();
    holds.join().unwrap();
    assert!(answer(&mut writer, now).1.is_some());

    // Also when the recording is over before there is a file.
    writer.hear(begin(&played, 2), now);
    let (goes, holds) = hold(&disk.waits, 100);
    write(&mut writer, played.slots(50, 50), now);
    writer.end();
    goes.send(()).unwrap();
    writer.close();
    holds.join().unwrap();
    let [first, second] = &files(folder.path())[..] else { panic!("two files") };
    let (first, second) = (read(first), read(second));
    assert_shows(&first, 0, 200);
    assert_eq!(first.sound, heard(&packets, 0));
    assert_shows(&second, 200, 250);
    assert!(first.has_index && second.has_index);
    // Each at its end, and more often when all of this takes seconds.
    assert!(disk.sure.load(Ordering::Relaxed) >= 2);
}

#[test]
fn after_an_error_it_goes_on_with_another_file() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), SIZE), Instant::now());
    assert_eq!(writer.hear(Message::Free(5 * GB), now), None);
    let mut finished = writer.finished();
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    assert!(told(&mut writer, played.slots(40, 40), now).1.is_some());

    disk.is_broken.store(true, Ordering::Relaxed);
    let mut answers = Vec::new();
    while answers.is_empty() {
        assert!(now.elapsed() < Duration::from_secs(20), "it does not notice");
        answers.extend(write(&mut writer, played.slots(5, 5), now));
        sleep(Duration::from_millis(5));
    }
    assert_eq!(answers, [(1, None)]);
    disk.is_broken.store(false, Ordering::Relaxed);
    let soon = now + Duration::from_millis(9900);
    assert!(write(&mut writer, played.slots(5, 1), soon).is_empty());
    assert_eq!(disk.begun.load(Ordering::Relaxed), 1, "not with each key picture");

    let later = now + Duration::from_secs(10);
    let not_key = played.next(false);
    assert!(write(&mut writer, not_key, later).is_empty());
    assert!(told(&mut writer, played.slots(30, 30), later).1.is_some());
    writer.close();
    let second = &files(folder.path())[1];
    let complete = Answer::Finished(second.to_str().unwrap().into());
    assert_eq!((finished.try_recv(), finished.try_recv().ok()), (Ok(complete), None), "the first one is not");
    let second = read(second);
    assert!(second.has_index && second.pictures.len() == 30, "{second:?}");
}

/// It went away just now, so nobody knew before that no file can begin.
#[test]
fn a_folder_that_is_not_there_is_tried_again() {
    let folder = tempfile::tempdir().unwrap();
    let disk = folder.path().join("disk");
    let mine = Mine { folder: Folder::new(&disk), ..Mine::new(&folder) };
    let (mut writer, now) = (Writer::new(mine, SIZE), Instant::now());
    let mut played = Played::new();
    writer.hear(begin(&played, 1), now);
    assert_eq!(told(&mut writer, played.slots(1, 1), now), (1, None));
    std::fs::create_dir(&disk).unwrap();
    write(&mut writer, played.slots(5, 1), now + Duration::from_millis(9900));
    assert!(files(&disk).is_empty(), "not with each key picture");
    let later = now + Duration::from_secs(10);
    assert!(told(&mut writer, played.slots(5, 5), later).1.is_some());
    writer.close();
    assert_eq!(read(&files(&disk)[0]).pictures.len(), 5);
}

#[test]
fn the_length_of_the_file_is_known_while_it_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let (mut writer, now) = (Writer::new(Mine::new(&folder), SIZE), Instant::now());
    let (mut played, room) = (Played::new(), writer.room());
    let length = || match room() {
        Answer::Room(room) => room.file,
        other => panic!("{other:?}"),
    };
    writer.hear(begin(&played, 1), now);
    assert_eq!(length(), None);
    let name = told(&mut writer, played.slots(1, 1), now).1.unwrap();
    // It comes onto the disk while more is made.
    let on_disk = || std::fs::metadata(folder.path().join(&name)).unwrap().len();
    let end = Instant::now() + Duration::from_secs(20);
    while on_disk() < 10_000 {
        assert!(Instant::now() < end, "only {} bytes", on_disk());
        write(&mut writer, played.slots(5, 5), now);
    }
    let (before, length, after) = (on_disk(), length().unwrap(), on_disk());
    assert!((before..=after).contains(&length), "{length} is not between {before} and {after}");
    writer.hear(Message::End, now);
    assert!(matches!(room(), Answer::Room(Room { file: None, .. })), "it is not written any more");
    writer.close();
}

#[test]
fn the_disk_is_not_filled() {
    let folder = tempfile::tempdir().unwrap();
    let disk = Mine::new(&folder);
    let (mut writer, now) = (Writer::new(disk.clone(), SIZE), Instant::now());
    assert_eq!(writer.hear(Message::Free(5 * GB), now), None);
    let mut played = Played::new();
    let left = |bytes| disk.left.store(bytes, Ordering::Relaxed);
    left(7 * GB);
    assert_eq!(writer.room()(), Answer::Room(Room { left: 2 * GB, free: Some(7 * GB), file: None }));
    left(5 * GB - 1);
    assert_eq!(writer.room()(), Answer::Room(Room { left: 0, free: Some(5 * GB - 1), file: None }));
    writer.hear(begin(&played, 1), now);
    // One word, though each picture is a key picture.
    assert_eq!(told(&mut writer, played.slots(1, 1), now), (1, None));
    assert!(write(&mut writer, played.slots(5, 1), now).is_empty());
    assert!(files(folder.path()).is_empty());

    // Not at once again when there is a little more.
    let mut at = now + Duration::from_secs(10);
    left(5 * GB);
    assert_eq!(told(&mut writer, played.slots(5, 5), at), (1, None));
    left(6 * GB);
    at += Duration::from_secs(10);
    assert!(told(&mut writer, played.slots(35, 35), at).1.is_some());
    left(5 * GB);
    assert!(write(&mut writer, played.slots(30, 40), at).is_empty());
    left(5 * GB - 1);
    assert_eq!(write(&mut writer, played.slots(30, 40), at), [(1, None)]);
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
    let (mut writer, now) = (Writer::new(disk.clone(), SIZE), Instant::now());
    let mut finished = writer.finished();
    let mut played = Played::new();
    let (goes, slow) = hold(&disk.stands, 300);
    for run in 1..=2 {
        writer.hear(begin(&played, run), now);
        let answer = told(&mut writer, played.slots(40, 40), now);
        assert_eq!((answer.0, answer.1.is_some()), (run, true));
    }
    // The second one is whole long before the first.
    writer.end();
    sleep(Duration::from_millis(100));
    goes.send(()).unwrap();
    writer.close();
    assert!(slow.is_finished(), "it did not wait for the first one");
    let files = files(folder.path());
    assert_eq!(files.len(), 2);
    let last = Answer::Finished(files[1].to_str().unwrap().into());
    assert_eq!((finished.try_recv(), finished.try_recv().ok()), (Ok(last), None), "never an older one again");
    for (n, file) in (0..).zip(&files) {
        let read = read(file);
        assert!(read.has_index);
        assert_shows(&read, 40 * n, 40 * (n + 1));
    }
}
