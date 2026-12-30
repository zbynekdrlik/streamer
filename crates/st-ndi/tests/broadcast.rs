//! From the engine's sockets into a network that is only pretended.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{LIMIT, Rig, grey, grid, level, now, slot_of, until};
use ndi_output::{
    How, Network, Outputs, PictureForm, Sender, SentPicture, SentSound, Slot, SoundSender, Source, Told,
    Wanted,
};
use st_ndi::Broadcast;

const SIZE: (u32, u32) = (4, 2);

/// What went out: the slot with its brightness, and the slot with its loudness.
#[derive(Default)]
struct Sent {
    pictures: Vec<(u64, u8)>,
    sounds: Vec<(u64, f32)>,
}

#[derive(Clone, Default)]
struct Pretend(Arc<Mutex<Sent>>);

fn broadcast(rig: &Rig) -> Broadcast {
    let runtime = rig.runtime.handle().clone();
    Broadcast { grid: grid(), sights: rig.path("sights"), sounds: rig.path("sounds"), runtime }
}

impl Network for Pretend {
    fn sender(&self, name: &str, rate: NonZeroU32) -> anyhow::Result<Box<dyn Sender>> {
        assert_eq!((name, rate.get()), ("stream", 30));
        Ok(Box::new(self.clone()))
    }
}

impl Sender for Pretend {
    fn follow_network(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    fn receivers(&self) -> u32 {
        1
    }

    fn port(&self) -> Option<u16> {
        Some(5961)
    }

    fn picture(&mut self, picture: &SentPicture) -> anyhow::Result<()> {
        if picture.form == PictureForm::Nv12 && (picture.width, picture.height) == SIZE {
            assert_eq!(picture.pixels[8..], [128; 4]);
        }
        let seen = (slot_of(picture.timecode_100ns), picture.pixels[1]);
        self.0.lock().unwrap().pictures.push(seen);
        Ok(())
    }

    fn voice(&mut self) -> Box<dyn SoundSender> {
        Box::new(self.clone())
    }
}

impl SoundSender for Pretend {
    fn sound(&mut self, sound: &SentSound) -> anyhow::Result<()> {
        assert_eq!((sound.sample_rate, sound.channels, sound.planes.len()), (48_000, 2, 3200));
        let (left, right) = sound.planes.split_at(1600);
        assert!(left.iter().all(|it| *it == left[0]) && right.iter().all(|it| *it == -left[0]));
        self.0.lock().unwrap().sounds.push((slot_of(sound.timecode_100ns), left[0]));
        Ok(())
    }
}

#[test]
fn picture_and_sound_go_out_with_their_slots_also_after_the_engine_was_away() {
    let rig = Rig::new();
    let engine = rig.engine(SIZE);
    let sky = Pretend::default();
    let rate = NonZeroU32::new(30).unwrap();
    let mut outputs = Outputs::new(Arc::new(broadcast(&rig)), Arc::new(sky.clone()), rate, &["it"]);
    let wanted = Wanted { name: "stream".into(), show: String::new(), on: true, may_be_dark: false };
    let wanted = BTreeMap::from([("it".to_owned(), wanted)]);
    outputs.follow(&wanted);
    engine.waits_for_both();

    let all_of = |first: u64, slots: u64| {
        let sent = sky.0.lock().unwrap();
        let mine = first..first + slots;
        let pictures: Vec<_> = sent.pictures.iter().filter(|it| mine.contains(&it.0) && it.1 != 16).collect();
        let sounds: Vec<_> = sent.sounds.iter().filter(|it| mine.contains(&it.0)).collect();
        (pictures.iter().map(|it| **it).collect::<Vec<_>>(), sounds.iter().map(|it| **it).collect::<Vec<_>>())
    };
    let came = |last: u64| {
        let sent = sky.0.lock().unwrap();
        let picture = sent.pictures.iter().rev().any(|it| it.0 == last && it.1 != 16);
        picture && sent.sounds.last().is_some_and(|it| it.0 >= last)
    };
    let expected = |first: u64, slots: u64| {
        let slots = first..first + slots;
        (
            slots.clone().map(|n| (n, grey(n))).collect::<Vec<_>>(),
            slots.map(|n| (n, level(n))).collect::<Vec<_>>(),
        )
    };
    let first = engine.plays(30);
    until("the last ones", || came(first + 29));
    assert_eq!(all_of(first, 30), expected(first, 30));
    let well = Told { receivers: 1, how: How::Well };
    assert_eq!(outputs.report()["it"], well);

    // Nobody loses the output: it is black and silent.
    drop(engine);
    until("black", || sky.0.lock().unwrap().pictures.last().is_some_and(|it| it.1 == 16));
    until("it is told", || sky.0.lock().unwrap().pictures.iter().filter(|it| it.1 == 16).count() > 5);
    assert!(matches!(&outputs.report()["it"].how, How::Lost(why) if why == "no picture comes"));
    assert_eq!(sky.0.lock().unwrap().sounds.last().unwrap().1, 0.0);

    let engine = rig.engine(SIZE);
    engine.waits_for_both();
    let first = engine.plays(30);
    until("the last ones again", || came(first + 29));
    assert_eq!(all_of(first, 30), expected(first, 30));
    assert_eq!(outputs.report()["it"], well);
    outputs.end(Instant::now() + LIMIT);
    until("nobody takes it any more", || {
        engine.see(1);
        engine.hear(1);
        engine.sights.receiver_count() + engine.sounds.receiver_count() == 0
    });
}

/// Two of them wait for a network that is held up, and they are the newest ones.
#[test]
fn a_slow_network_gets_no_old_pictures() {
    let rig = Rig::new();
    let engine = rig.engine(SIZE);
    let mut pictures = broadcast(&rig).pictures("").unwrap();
    until("it looks", || engine.sights.receiver_count() == 1);
    assert!(pictures.next(Duration::from_millis(1)).unwrap().is_none(), "there is none yet");
    for slot in 1..=20 {
        engine.see(slot);
        std::thread::sleep(Duration::from_millis(5));
    }
    // The last one gets there soon, too.
    std::thread::sleep(Duration::from_millis(200));
    let mut next = |within| {
        pictures.next(within).unwrap().map(|picture| (slot_of(picture.timecode_100ns), picture.pixels.len()))
    };
    assert_eq!([next(LIMIT), next(LIMIT)], [Some((19, 12)), Some((20, 12))]);
    assert_eq!(next(Duration::from_millis(50)), None);
    engine.see(21);
    assert_eq!(next(LIMIT), Some((21, 12)));
}

/// After a network that was held up it asks for many old ones. The next one that comes must not be late for that.
#[test]
fn sound_that_can_not_come_any_more_is_not_waited_for() {
    let rig = Rig::new();
    let mut sound = broadcast(&rig).sound("").unwrap();
    let began = Instant::now();
    let old = now().0 - 60;
    for slot in old..old + 20 {
        assert_eq!(sound.of(Slot(slot)).unwrap(), vec![[0.0; 2]; 1600]);
    }
    assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
}
