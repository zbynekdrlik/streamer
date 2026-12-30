//! The program with the real nstack, and a receiver on the same computer. CI has no nstack:
//! `NSTACK_DIR=<folder with libnstack.so> cargo nextest run --release -p st-ndi --test network`.

mod common;

use std::collections::BTreeMap;
use std::ops::Range;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use av_ndi::library::NdiLibrary;
use av_ndi::ndi::{NdiReceiver, Received, RecvColor, RecvOptions};
use common::{LIMIT, Rig, grey, level, slot_of};
use st_beside::hear;
use st_beside::ndi::Goes;
use tokio::net::UnixStream;
use tokio::time::timeout;

/// Nothing real has this name.
const NAME: &str = "streamer-test";

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How bright the picture of a slot was, and how loud its sound.
#[derive(Default)]
struct Came {
    pictures: BTreeMap<u64, u8>,
    sounds: BTreeMap<u64, f32>,
}

impl Came {
    fn take(&mut self, receiver: &mut NdiReceiver) {
        match receiver.capture(10).unwrap() {
            Some(Received::Video(picture)) => {
                assert_eq!((picture.width, picture.height), (1920, 1080));
                // UYVY: the brightness is every second byte.
                let slot = slot_of(picture.timecode_100ns);
                let before = self.pictures.insert(slot, picture.data[1]);
                // In the slot in which the engine comes back it was black at first.
                assert!(before.is_none_or(|bright| bright == 16), "{slot} came twice: {before:?}");
            }
            Some(Received::Audio(sound)) => {
                assert_eq!(sound.interleaved_f32.len(), 3200);
                let slot = slot_of(sound.timecode_100ns);
                assert_eq!(self.sounds.insert(slot, sound.interleaved_f32[1600]), None, "twice");
            }
            None => {}
        }
    }

    /// From this slot on all are there, and right.
    fn is_whole(&self, slots: Range<u64>) {
        for slot in slots {
            let (picture, sound) = (self.pictures.get(&slot), self.sounds.get(&slot));
            assert!(picture.is_some_and(|it| it.abs_diff(grey(slot)) <= 2), "{slot}: {picture:?}");
            assert!(sound.is_some_and(|it| (it - level(slot)).abs() < 0.001), "{slot}: {sound:?}");
        }
    }
}

/// The engine is there for ten seconds. Gives its slots, when the last one came.
fn plays(rig: &Rig, receiver: &mut NdiReceiver, came: &mut Came) -> Range<u64> {
    let engine = rig.engine((1920, 1080));
    let played = thread::spawn(move || {
        engine.waits_for_both();
        engine.plays(300)
    });
    while !played.is_finished() {
        came.take(receiver);
    }
    let first = played.join().unwrap();
    let end = Instant::now() + LIMIT;
    while came.sounds.keys().last().is_none_or(|last| *last < first + 299) {
        assert!(Instant::now() < end, "the last sound does not come");
        came.take(receiver);
    }
    first..first + 300
}

/// Waits until the program says this of itself.
fn news(rig: &Rig, wanted: impl Fn(&Goes) -> bool) -> Goes {
    let said = async {
        let mut news = UnixStream::connect(rig.path("news")).await.unwrap();
        loop {
            let goes: Goes = hear(&mut news).await.unwrap().expect("it hangs up");
            if wanted(&goes) {
                break goes;
            }
        }
    };
    rig.runtime.block_on(async { timeout(LIMIT, said).await.expect("it does not say it") })
}

#[test]
fn picture_and_sound_come_with_their_slots() {
    let rig = Rig::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-ndi"));
    command.arg("--sights").arg(rig.path("sights")).arg("--sounds").arg(rig.path("sounds"));
    command.arg("--news").arg(rig.path("news")).arg("--mark").arg(rig.path("mark")).args(["--name", NAME]);
    let mut program = Program(command.spawn().unwrap());
    let options =
        RecvOptions { color: RecvColor::UyvyBgra, library: NdiLibrary::Nstack, ..RecvOptions::default() };
    let mut receiver = NdiReceiver::connect_with_options(10, NAME, options, |sources, _| {
        sources.iter().map(|source| &source.name).find(|name| name.contains(NAME)).cloned()
    })
    .unwrap();

    // Until the engine is there only black goes out.
    let goes = news(&rig, |goes| goes.receivers == 1 && goes.trouble.is_some());
    assert_eq!(
        (goes.name.as_str(), goes.trouble.as_deref()),
        (receiver.source_name(), Some("no picture comes"))
    );
    let mut came = Came::default();
    // The first ones after somebody came can be missing.
    let first = plays(&rig, &mut receiver, &mut came);
    came.is_whole(first.start + 30..first.end);
    news(&rig, |goes| goes.receivers == 1 && goes.trouble.is_none());
    // The engine starts again, and the receiver stays.
    let back = Instant::now() + Duration::from_secs(3);
    while Instant::now() < back {
        came.take(&mut receiver);
    }
    let second = plays(&rig, &mut receiver, &mut came);
    came.is_whole(second.start + 30..second.end);
    let black = came.pictures.range(first.end..second.start).filter(|(_, bright)| **bright == 16).count();
    assert!(black >= 30, "{black} black ones between");

    let id = program.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &id]).status().unwrap().success());
    let end = Instant::now() + LIMIT;
    while program.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "it does not end");
        came.take(&mut receiver);
    }
}
