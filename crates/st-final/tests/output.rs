//! What PGM shows and lets hear when everything goes well, and when something is missing, late or gone.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::ops::Range;
use std::sync::Arc;

use st_beside::back::{Comes, Counts};
use st_beside::written::{Run, Written};
use st_final::{DELAY, GONE, Line, News, Next, Output, PATIENCE, Turn};
use st_send::{Packet, Picture, Reader, Tag, Tags};
use st_sound::{Aac, PICTURE, RATE};

/// The number of the first picture, some time in 2027.
const FIRST: i64 = 53_961_000_000;

/// An engine, restreamer behind it and a page that looks.
struct Rig {
    aac: Aac,
    slot: i64,
    /// The first slot that the page has not had yet, and what came for it.
    turns: i64,
    came: Vec<News>,
    run: Option<u64>,
    /// The connection to restreamer, and so many slots until what goes there is back.
    tags: Option<Tags>,
    takes: i64,
    /// What is on its way back.
    way: VecDeque<(i64, Tag)>,
    reader: Reader,
    output: Output,
    looks: bool,
    /// Restreamer gets no sound.
    is_mute: bool,
    /// What the encoder leaves out.
    spoils: fn(i64) -> bool,
    /// What restreamer does not get.
    loses: fn(i64) -> bool,
}

impl Rig {
    fn new() -> Self {
        Self {
            aac: Aac::new(320_000, FIRST * PICTURE as i64).unwrap(),
            slot: FIRST,
            turns: FIRST,
            came: Vec::new(),
            run: None,
            tags: None,
            takes: 1,
            way: VecDeque::new(),
            reader: Reader::default(),
            output: Output::default(),
            looks: true,
            is_mute: false,
            spoils: |_| false,
            loses: |_| false,
        }
    }

    fn broadcasts(&mut self, run: u64) {
        self.run = Some(run);
        self.connects();
    }

    /// Restreamer takes something and gives it back.
    fn connects(&mut self) {
        self.tags = Some(Tags::new(self.aac.config()));
        self.reader = Reader::default();
        self.way.clear();
        // The number counts only for who is asked.
        self.came.push(News::Begins(self.run.unwrap_or_default()));
    }

    /// How many slots since the first one.
    fn passed(&self) -> i64 {
        self.slot - FIRST
    }

    /// One slot of the engine, and what the page has of it.
    fn step(&mut self) -> Turn {
        self.engine();
        self.page().pop().unwrap()
    }

    /// All slots since the last time.
    fn page(&mut self) -> Vec<Turn> {
        let next = Next { first: self.turns, now: self.slot - 1 };
        self.turns = self.slot;
        if next.first < next.now {
            self.output.held_up(next);
        }
        for news in self.came.drain(..) {
            match news {
                News::Engine => self.output.engine_begins(),
                News::Written(written) => self.output.written(next, written),
                News::Begins(run) => self.output.begins(run),
                News::Came(run, packet) => self.output.came(next, run, packet),
            }
        }
        (next.first..=next.now).map(|slot| self.output.turn(slot, self.looks)).collect()
    }

    fn engine(&mut self) {
        let n = self.passed();
        let tone = |place: usize| {
            let at = (n as usize * PICTURE + place) as f32 / RATE as f32;
            [0.5 * (TAU * 1000.0 * at).sin(); 2]
        };
        let sound: Vec<_> = (0..PICTURE).map(tone).collect();
        let sound = self.aac.write(&sound).into_iter().map(|packet| {
            let st_sound::Packet { at, data } = packet.unwrap();
            Packet::Sound(st_send::Sound { at, data })
        });
        let mut packets: Vec<_> = sound.collect();
        if !(self.spoils)(n) {
            let is_key = n % 60 == 0;
            let sets = [0, 0, 0, 1, 0x67, 77, 0, 30, 0, 0, 0, 1, 0x68, 0xee, 0, 0, 0, 1, 0x65];
            let start = if is_key { &sets[..] } else { &[0, 0, 0, 1, 0x41] };
            let data = [start, &[1, n as u8 | 1]].concat();
            packets.push(Packet::Picture(Picture { slot: self.slot, is_key, data }));
        }
        for packet in packets {
            if let Some(tags) = &mut self.tags
                && self.run.is_some()
                && !(self.loses)(n)
                && !(self.is_mute && matches!(packet, Packet::Sound(_)))
            {
                let sent = tags.of(&packet).into_iter().map(|tag| (self.slot + self.takes, tag));
                self.way.extend(sent);
            }
            let run = self.run.map(|number| Run { number, to: "".into() });
            self.came.push(News::Written(Written { run, packet }));
        }
        while let Some((_, tag)) = self.way.pop_front_if(|(at, _)| *at <= self.slot) {
            if let Some(packet) = self.reader.read(&tag) {
                self.came.push(News::Came(self.run.unwrap_or_default(), packet));
            }
        }
        self.slot += 1;
    }

    fn steps(&mut self, count: i64) -> Vec<Turn> {
        (0..count).map(|_| self.step()).collect()
    }
}

/// How loud it is, 0.5 for the tone of the test. What is half a hole is between.
fn peak(turn: &Turn) -> f32 {
    turn.sound.iter().fold(0.0, |peak, [left, right]| peak.max(left.abs()).max(right.abs()))
}

fn is_heard(turn: &Turn) -> bool {
    peak(turn) > 0.45
}

/// The places of what the page decodes.
fn places(turn: &Turn) -> Vec<i64> {
    turn.pictures.iter().map(|it| it.slot).collect()
}

fn last(turns: &[Turn]) -> Counts {
    turns.last().unwrap().counts
}

/// Without the number of all pictures, and what is no fault.
fn faults(turns: &[Turn]) -> Counts {
    Counts { pictures: 0, unseen: 0, ..last(turns) }
}

#[test]
fn while_nothing_is_broadcast_the_page_shows_what_the_encoders_write() {
    let mut rig = Rig::new();
    let turns = rig.steps(200);
    let (first, rest) = turns.split_at(DELAY as usize);
    assert!(first.iter().all(|it| it.comes == Comes::No && it.pictures.is_empty() && peak(it) == 0.0));
    for (n, turn) in (0..).zip(rest) {
        assert_eq!((turn.comes, places(turn)), (Comes::FromEngine, vec![FIRST + n]), "{n}");
        assert!(n < 2 || is_heard(turn), "{n}: {}", peak(turn));
    }
    assert_eq!(last(&turns), Counts { pictures: 200 - DELAY as u64, ..Counts::default() });
}

#[test]
fn in_a_broadcast_it_shows_what_restreamer_gives_back() {
    let mut rig = Rig::new();
    rig.steps(100);
    rig.broadcasts(7);
    // Restreamer begins with the next key picture, the 120th. Until then the other one goes on.
    let turns = rig.steps(200);
    let begins = (20 + rig.takes + DELAY) as usize;
    for (n, turn) in turns.iter().enumerate() {
        assert!(is_heard(turn), "{n}: {}", peak(turn));
        let (comes, place) = match n < begins {
            true => (Comes::FromEngine, FIRST + 100 + n as i64 - DELAY),
            false => (Comes::FromRestreamer, (n - begins) as i64),
        };
        assert_eq!((turn.comes, places(turn)), (comes, vec![place]), "{n}");
    }
    assert_eq!(faults(&turns), Counts::default());
    // It is over, and the picture of the encoders is there at once, with what the decoder needs for it.
    rig.run = None;
    let turns = rig.steps(10);
    let place = FIRST + 300 - DELAY;
    assert_eq!(places(&turns[0]), (FIRST + 240..=place).collect::<Vec<_>>());
    assert!(turns[0].pictures[0].is_key);
    assert_eq!(places(&turns[1]), [place + 1]);
    assert!(turns.iter().all(|it| it.comes == Comes::FromEngine && is_heard(it)));
    assert_eq!(faults(&turns), Counts::default());
}

#[test]
fn a_picture_that_never_comes_is_missing() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    // The encoder had no time for three of them. Their sound is there.
    rig.spoils = |n| (100..103).contains(&n);
    let turns = rig.steps(60);
    let shown: Vec<_> = turns.iter().flat_map(places).collect();
    let passed = 70 - DELAY - rig.takes;
    assert_eq!(shown, (passed..passed + 60).filter(|n| !(100..103).contains(n)).collect::<Vec<_>>());
    assert_eq!(turns.iter().filter(|it| it.pictures.is_empty()).count(), 3, "the one before them stays");
    assert!(turns.iter().all(is_heard));
    assert_eq!(faults(&turns), Counts { missing: 3, ..Counts::default() });
}

#[test]
fn what_restreamer_did_not_get_is_neither_seen_nor_heard() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    rig.loses = |n| (100..115).contains(&n);
    let turns = rig.steps(60);
    assert_eq!(turns.iter().filter(|it| it.pictures.is_empty()).count(), 15);
    let silent = turns.iter().filter(|it| peak(it) < 0.05).count();
    assert!((12..=15).contains(&silent), "{silent} of 15 slots");
    let Counts { missing, late, silent, .. } = last(&turns);
    assert_eq!((missing, late), (15, 0));
    // To a piece of the sound.
    assert!(silent.abs_diff(15 * PICTURE as u64) <= 1024, "{silent}");
}

#[test]
fn a_hiccup_that_is_shorter_than_the_delay_is_seen_by_nobody() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    let passed = 70 - DELAY - rig.takes;
    // All of it comes at once afterwards. A piece of the sound is written only when it is whole, so that comes later than
    // the picture even so, by some 40 ms.
    let lasts = DELAY - 2;
    let mut turns = Vec::new();
    for n in 0..60 {
        rig.takes = if (20..20 + lasts).contains(&n) { 20 + lasts - n } else { 1 };
        turns.extend(rig.steps(1));
    }
    assert_eq!(
        turns.iter().map(places).collect::<Vec<_>>(),
        (passed..passed + 60).map(|n| vec![n]).collect::<Vec<_>>()
    );
    assert!(turns.iter().all(is_heard));
    assert_eq!(faults(&turns), Counts::default());
}

#[test]
fn a_way_that_is_always_uneven_is_seen_by_nobody() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.takes = 3;
    rig.steps(70);
    let passed = 70 - DELAY - rig.takes;
    let mut turns = Vec::new();
    for n in 0..300 {
        rig.takes = [3, 1, 2, 3, 2, 1, 1][n % 7];
        turns.extend(rig.steps(1));
    }
    let shown: Vec<_> = turns.iter().map(places).collect();
    assert_eq!(shown, (passed..passed + 300).map(|n| vec![n]).collect::<Vec<_>>());
    assert_eq!(faults(&turns), Counts::default());
}

#[test]
fn what_comes_twice_counts_once() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    let mut turns = Vec::new();
    for _ in 0..200 {
        rig.engine();
        let twice = |news| match news {
            News::Came(run, packet @ Packet::Picture(_)) => {
                vec![News::Came(run, packet.clone()), News::Came(run, packet)]
            }
            news => vec![news],
        };
        rig.came = std::mem::take(&mut rig.came).into_iter().flat_map(twice).collect();
        turns.extend(rig.page());
    }
    assert!(turns[20..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)));
    assert_eq!(faults(&turns), Counts::default());
}

#[test]
fn what_was_counted_outlasts_a_new_beginning() {
    let at = |slot| Next { first: slot, now: slot };
    let picture = |slot, is_key| Packet::Picture(Picture { slot, is_key, data: Vec::new() });
    let (mut line, mut sound) = (Line::default(), [[0.0; 2]; PICTURE]);
    for n in 0..40 {
        line.take(at(n), picture(n, n == 0));
        line.turn(n, &mut sound);
    }
    line.take(at(60), picture(40, false));
    line.take(at(60), picture(0, true));
    assert_eq!(line.turn(60, &mut sound).late, 1);
}

#[test]
fn what_comes_late_is_seen_as_a_stutter_and_then_it_goes_on_in_time() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    let passed = 70 - DELAY - rig.takes;
    let mut turns = Vec::new();
    for n in 0..60 {
        rig.takes = if (20..40).contains(&n) { 40 - n } else { 1 };
        turns.extend(rig.steps(1));
    }
    let shown: Vec<_> = turns.iter().map(places).collect();
    let stands = shown.iter().filter(|it| it.is_empty()).count();
    assert_eq!(stands, 20 - DELAY as usize - 1, "{shown:?}");
    // What came too late is decoded, and only the last one of it is seen.
    assert_eq!(shown[40].len(), stands + 1);
    assert_eq!(shown[41..], (passed + 41..passed + 60).map(|n| vec![n]).collect::<Vec<_>>());
    let counts = faults(&turns);
    assert_eq!((counts.missing, counts.late), (0, stands as u64));
    assert!(counts.silent > 10 * PICTURE as u64, "{counts:?}");
}

#[test]
fn what_is_always_late_gets_a_new_time() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    // From now on all of it takes half a second longer.
    rig.takes = 16;
    let turns = rig.steps(200);
    assert!(turns[120..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)));
    assert_eq!(last(&turns).late, 61);
    let before = last(&turns);
    // And when it is quick again, nobody waits longer than needed.
    rig.takes = 0;
    let turns = rig.steps(200);
    assert!(turns[120..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)));
    assert_eq!((last(&turns).late, last(&turns).missing), (before.late, before.missing));
    assert_eq!(places(turns.last().unwrap()), [470 - 1 - DELAY]);
}

#[test]
fn a_way_that_gets_a_little_longer_lets_no_sound_be_missing_for_long() {
    for longer in 1..=DELAY + 1 {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        rig.steps(70);
        rig.takes += longer;
        let settles = last(&rig.steps(100));
        let turns = rig.steps(600);
        // While the sound is there in time nothing has to change.
        let shift = if longer <= DELAY - 2 { 1 + DELAY } else { rig.takes + DELAY };
        assert_eq!(places(turns.last().unwrap()), [rig.passed() - 1 - shift], "{longer} slots");
        assert_eq!(last(&turns).silent, settles.silent, "{longer} slots");
        assert!(turns.iter().all(|it| it.pictures.len() == 1 && is_heard(it)), "{longer} slots");
    }
}

/// Then some of it is in time, and that must not hide that the rest never is.
#[test]
fn a_way_that_gets_longer_and_uneven_lets_no_sound_be_missing_for_long() {
    for (longer, uneven) in [(3, 2), (4, 2), (4, 3), (5, 1), (6, 3)] {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        rig.steps(70);
        let mut steps = |count| {
            let one = |_| {
                rig.takes = 1 + longer + if rig.passed() % 10 == 0 { uneven } else { 0 };
                rig.steps(1)
            };
            (0..count).flat_map(one).collect::<Vec<_>>()
        };
        let settles = steps(100);
        let what = format!("{longer} slots, now and then {uneven} more");
        // Its new time is the right one at once, also when what comes just then is one of the late ones.
        for (n, turn) in (70..).zip(&settles) {
            assert!(places(turn).iter().all(|place| n - place <= 1 + longer + DELAY), "{what}: {n}");
        }
        let settles = last(&settles);
        let turns = steps(600);
        assert_eq!(last(&turns).silent, settles.silent, "{what}");
        assert!(turns.iter().all(|it| it.pictures.len() == 1 && is_heard(it)), "{what}");
    }
}

/// After it the time stays, and what is wrong then counts as always.
#[test]
fn a_hiccup_hides_nothing_that_comes_after_it() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    for n in 0..8 {
        rig.takes = 8 - n;
        rig.steps(1);
    }
    rig.takes = 1;
    let before = last(&rig.steps(62));
    rig.loses = |n| (145..148).contains(&n);
    let after = last(&rig.steps(40));
    assert_eq!(after.missing - before.missing, 3);
    let silent = after.silent - before.silent;
    assert!(silent.abs_diff(3 * PICTURE as u64) <= 1024, "{silent}");
}

#[test]
fn hiccups_alone_change_no_time() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(70);
    for n in 0..400 {
        // Seven slots each two seconds and a half.
        rig.takes = if n % 75 < 7 { 8 - n % 75 } else { 1 };
        rig.steps(1);
    }
    rig.takes = 1;
    assert_eq!(places(rig.steps(1).last().unwrap()), [470 - 1 - DELAY]);
}

/// The time is that of the earliest, and most of it comes one slot later.
#[test]
fn a_hiccup_costs_nothing_once_it_is_over() {
    for lasts in [5, 8, 20] {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        let mut turns = Vec::new();
        for n in 0..500 {
            rig.takes = match n - 230 {
                hiccup if (0..lasts).contains(&hiccup) => lasts - hiccup,
                _ => i64::from(n % 100 != 10),
            };
            turns.extend(rig.steps(1));
        }
        let over = 230 + lasts + 2;
        for (n, turn) in (0..).zip(&turns).skip(50).filter(|(n, _)| !(232..over).contains(n)) {
            assert_eq!((places(turn), is_heard(turn)), (vec![n - DELAY], true), "{lasts} slots: {n}");
        }
        let costs = faults(&turns[..over as usize]);
        assert_eq!(faults(&turns), costs, "{lasts} slots");
        assert_eq!(costs == Counts::default(), lasts == 5, "{costs:?}");
    }
}

#[test]
fn hiccups_that_come_soon_one_after_the_other_count_whole() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    let mut late = |hiccups: &[(i64, i64)]| {
        let before = last(&rig.steps(1)).late;
        let begin = rig.passed();
        for n in 0..200 {
            let hiccup = hiccups.iter().find(|(from, lasts)| (*from..from + lasts).contains(&n));
            rig.takes = hiccup.map_or(1, |(from, lasts)| from + lasts - n + 1);
            rig.steps(1);
        }
        assert_eq!(rig.passed() - begin, 200);
        last(&rig.steps(1)).late - before
    };
    late(&[]);
    let one = late(&[(0, 20)]);
    assert!(one > 10, "{one}");
    for after in [25, 35, 45, 50, 59, 60, 61] {
        assert_eq!(late(&[(0, 20), (after, 20)]), 2 * one, "{after} slots later");
    }
}

/// It is heard again then, from where the new time begins. Nobody misses twice what was missing once.
#[test]
fn a_way_that_gets_longer_lets_each_sound_be_missing_once() {
    for longer in DELAY - 1..=2 * DELAY {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        rig.steps(70);
        rig.takes += longer;
        let before = last(&rig.steps(61 + longer));
        assert!(before.silent > 0, "{longer} slots");
        let turns = rig.steps(100);
        assert_eq!(last(&turns).silent, before.silent, "{longer} slots");
        assert!(turns[50..].iter().all(is_heard), "{longer} slots");
    }
}

#[test]
fn an_output_that_does_not_come_is_not_covered_up() {
    let mut rig = Rig::new();
    rig.steps(100);
    // Restreamer is not there.
    (rig.run, rig.tags) = (Some(1), None);
    let turns = rig.steps(PATIENCE + 100);
    let (waits, gone) = turns.split_at(PATIENCE as usize);
    assert!(waits.iter().all(|it| it.comes == Comes::FromEngine && it.pictures.len() == 1 && is_heard(it)));
    assert!(gone.iter().all(|it| it.comes == Comes::No && it.pictures.is_empty() && peak(it) == 0.0));
    assert_eq!(faults(&turns), Counts { missing: 100, silent: 100 * PICTURE as u64, ..Counts::default() });
    // It begins after all.
    rig.connects();
    let turns = rig.steps(120);
    assert!(turns[70..].iter().all(|it| it.comes == Comes::FromRestreamer && is_heard(it)));
}

#[test]
fn a_connection_that_breaks_is_seen_for_as_long_as_it_lasts() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(150);
    // It is there again after a second and begins with the next key picture, the 180th.
    rig.tags = None;
    let mut turns = rig.steps(30);
    rig.connects();
    turns.extend(rig.steps(60));
    let stands = turns.iter().filter(|it| it.pictures.is_empty()).count();
    assert_eq!(stands as i64, 30);
    assert_eq!((last(&turns).missing, last(&turns).late), (30, 0));
    assert!(turns.iter().all(|it| it.comes == Comes::FromRestreamer), "the picture stands that long");
    assert!(turns[40..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)));
    let after = turns.iter().skip_while(|it| !it.pictures.is_empty()).find_map(|it| it.pictures.first());
    assert_eq!(after.map(|it| (it.slot, it.is_key)), Some((0, true)));
    // And now for good.
    rig.tags = None;
    let turns = rig.steps(GONE + 50);
    let comes = turns.iter().filter(|it| it.comes == Comes::FromRestreamer).count();
    assert!((GONE..GONE + 10).contains(&(comes as i64)), "{comes}");
    assert_eq!(turns.last().unwrap().comes, Comes::No, "and never the picture of the encoders");
}

#[test]
fn whoever_comes_later_sees_the_picture_at_once() {
    let mut rig = Rig::new();
    rig.looks = false;
    let turns = rig.steps(100);
    assert!(turns.iter().all(|it| it.pictures.is_empty()), "nobody decodes for nobody");
    assert_eq!(last(&turns).pictures, 100 - DELAY as u64);
    rig.looks = true;
    let turn = rig.step();
    assert_eq!(places(&turn), (FIRST + 60..=FIRST + 100 - DELAY).collect::<Vec<_>>());
    assert!(turn.pictures[0].is_key);
    assert_eq!(rig.step().pictures.len(), 1);
}

#[test]
fn a_new_engine_begins_anew() {
    let mut rig = Rig::new();
    rig.steps(200);
    // Its clock was set back.
    (rig.slot, rig.turns) = (FIRST, FIRST);
    rig.aac = Aac::new(320_000, FIRST * PICTURE as i64).unwrap();
    rig.came.push(News::Engine);
    let turns = rig.steps(100);
    assert!(turns[DELAY as usize..].iter().all(|it| it.comes == Comes::FromEngine && it.pictures.len() == 1));
    // One that is away for good is no fault of a broadcast.
    let before = last(&turns);
    let turns: Vec<_> = (0..200).map(|n| rig.output.turn(rig.slot + n, true)).collect();
    assert_eq!(turns.last().unwrap().comes, Comes::No);
    assert!(last(&turns).silent - before.silent <= (GONE as u64 + 1) * PICTURE as u64);
}

#[test]
fn what_is_of_another_broadcast_is_left_out() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(100);
    let old = Arc::new(Picture { slot: 5000, is_key: true, data: vec![0, 0, 0, 1, 0x65, 1] });
    rig.run = Some(2);
    rig.tags = None;
    rig.step();
    rig.came.extend([News::Begins(1), News::Came(1, Packet::Picture((*old).clone()))]);
    let turns = rig.steps(PATIENCE - 10);
    assert!(turns.iter().all(|it| it.comes == Comes::FromEngine && !places(it).contains(&5000)));
}

#[test]
fn what_the_decoder_says_is_counted() {
    let mut output = Output::default();
    output.damaged(2);
    output.damaged(1);
    assert_eq!(output.turn(FIRST, true).counts, Counts { damaged: 3, ..Counts::default() });
}

#[test]
fn a_page_that_is_held_up_blames_nobody_for_it() {
    for (slots, reads_late) in [(1, false), (16, false), (5, true), (30, true), (80, true)] {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        rig.steps(70);
        (0..slots).for_each(|_| rig.engine());
        if reads_late {
            // Whoever takes it from the connections was held up, too.
            let mut came = Vec::new();
            for _ in 0..4 {
                rig.engine();
                came.append(&mut rig.came);
                rig.page();
            }
            rig.came = came;
        }
        rig.steps(1);
        let turns = rig.steps(70);
        let what = format!("{slots} slots, {reads_late}");
        assert_eq!(faults(&turns), Counts::default(), "{what}");
        assert_eq!(last(&turns).unseen, slots, "{what}");
        assert!(turns.iter().skip(1).all(|it| it.pictures.len() == 1 && is_heard(it)), "{what}");
        assert_eq!(places(turns.last().unwrap()), [rig.passed() - 1 - rig.takes - DELAY], "{what}");
    }
}

#[test]
fn what_is_wrong_while_the_page_has_time_again_is_counted() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(100);
    (0..30).for_each(|_| rig.engine());
    rig.steps(DELAY + 1);
    rig.loses = |n| (150..152).contains(&n);
    let turns = rig.steps(100);
    let Counts { missing, late, silent, .. } = last(&turns);
    assert_eq!((missing, late), (2, 0));
    assert!(silent.abs_diff(2 * PICTURE as u64) <= 1024, "{silent}");
}

/// What was due until so many slots later may come late because of that, and what is due from then on may not.
#[test]
fn what_comes_late_after_the_page_was_held_up_counts_from_one_slot_on() {
    for (first, late) in [(55, 0), (56, 1)] {
        let mut output = Output::default();
        let mut turn = |next: Next, places: Range<i64>| {
            if next.first < next.now {
                output.held_up(next);
            }
            for slot in places {
                let packet = Packet::Picture(Picture { slot, is_key: slot % 30 == 0, data: vec![] });
                output.written(next, Written { run: None, packet });
            }
            (next.first..=next.now).map(|slot| output.turn(slot, false).counts.late).last().unwrap()
        };
        let at = |slot| Next { first: slot, now: slot };
        (0..40).for_each(|slot| assert_eq!(turn(at(slot), slot..slot + 1), 0));
        let waits = first - DELAY - 1;
        assert_eq!(turn(Next { first: 40, now: 50 }, 40..waits), 0);
        (51..first).for_each(|slot| assert_eq!(turn(at(slot), 0..0), 0));
        assert_eq!(turn(at(first), waits..first), late, "the one of slot {} comes in {first}", first - 1);
    }
}

#[test]
fn a_page_that_misses_a_slot_now_and_then_still_sees_what_is_wrong() {
    for every in [4, 8, 30] {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        rig.steps(70);
        rig.is_mute = true;
        let mut turns = Vec::new();
        for n in 0..300 {
            rig.engine();
            if n % every > 0 {
                turns.extend(rig.page());
            }
        }
        turns.extend(rig.steps(1));
        let Counts { late, missing, silent, .. } = last(&turns);
        assert_eq!((late, missing), (0, 0), "{every}");
        assert!(silent.abs_diff(294 * PICTURE as u64) <= 2 * PICTURE as u64, "{every}: {silent}");
    }
}

#[test]
fn a_break_while_the_page_is_held_up_is_as_long_as_what_was_seen_of_it() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(150);
    // Ten slots of it are seen, and then the page has no time until it is over.
    rig.tags = None;
    rig.steps(DELAY + 10 + 1);
    (rig.passed()..180).for_each(|_| rig.engine());
    rig.connects();
    (0..30).for_each(|_| rig.engine());
    let turns = rig.steps(60);
    let Counts { missing, late, .. } = last(&turns);
    assert_eq!(late, 0);
    assert!((10..=10 + DELAY as u64 + 2).contains(&missing), "{missing}");
}

#[test]
fn a_page_that_is_held_up_again_and_again_in_a_break_counts_what_it_saw_of_it() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.steps(150);
    rig.tags = None;
    // What was on its way.
    rig.steps(DELAY + 1);
    let before = last(&rig.steps(1));
    for _ in 0..4 {
        (0..4).for_each(|_| rig.engine());
        // The fifth one has its time again.
        rig.steps(1);
    }
    rig.connects();
    let counts = last(&rig.steps(1));
    assert_eq!((counts.unseen - before.unseen, counts.missing - before.missing), (16, 1 + 4 + 1));
}

#[test]
fn a_page_that_is_held_up_when_a_broadcast_begins_waits_for_it_as_long() {
    for slots in [30, 89, 120] {
        let mut rig = Rig::new();
        rig.steps(50);
        rig.broadcasts(1);
        rig.steps(1);
        // Whoever takes it from restreamer was held up too, and comes a slot later.
        (0..slots).for_each(|_| rig.engine());
        let came = std::mem::take(&mut rig.came);
        let (of_engine, back): (Vec<_>, _) = came.into_iter().partition(|it| matches!(it, News::Written(_)));
        rig.came = of_engine;
        rig.page();
        rig.came = back;
        let turns = rig.steps(70);
        assert_eq!(faults(&turns), Counts::default(), "{slots}");
        assert_eq!(turns.last().unwrap().comes, Comes::FromRestreamer);
    }
}

#[test]
fn a_page_that_is_held_up_while_it_waits_waits_as_many_slots_as_it_sees() {
    let mut rig = Rig::new();
    rig.steps(100);
    (rig.run, rig.tags) = (Some(1), None);
    rig.steps(20);
    (0..30).for_each(|_| rig.engine());
    // The last one of them has its time.
    rig.page();
    let waits = rig.steps(PATIENCE - 21);
    assert!(waits.iter().all(|it| it.comes == Comes::FromEngine));
    assert_eq!(rig.step().comes, Comes::No);
}

/// Nobody waits for restreamer any more then, so the picture of the encoders must not come again.
#[test]
fn a_page_that_is_held_up_after_it_has_waited_does_not_wait_again() {
    for after in [0, 1, 20] {
        let mut rig = Rig::new();
        rig.steps(100);
        (rig.run, rig.tags) = (Some(1), None);
        rig.steps(PATIENCE + after);
        (0..30).for_each(|_| rig.engine());
        let mut turns = rig.page();
        turns.extend(rig.steps(40));
        assert!(turns.iter().all(|it| it.comes == Comes::No && it.pictures.is_empty()), "{after}");
    }
}

#[test]
fn what_restreamer_had_already_may_come_in_two_parts() {
    for after in [0, 1, 5, 10, 14, 20] {
        let mut rig = Rig::new();
        rig.broadcasts(1);
        let mut turns = Vec::new();
        for n in 0..120 {
            // The first thirty come all at once, but for the last ones of them.
            rig.takes = if n < 30 - after {
                30 - n
            } else if n < 30 {
                31 - n
            } else {
                1
            };
            turns.extend(rig.steps(1));
        }
        assert_eq!(faults(&turns), Counts::default(), "{after}");
        assert!(turns[40..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)), "{after}");
        assert_eq!(places(turns.last().unwrap()), [119 - 1 - DELAY], "{after}");
    }
}

#[test]
fn a_broadcast_without_any_sound_is_told() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    rig.is_mute = true;
    let turns = rig.steps(300);
    let silent = turns.iter().filter(|it| it.comes == Comes::FromRestreamer).count() as u64;
    assert!(silent > 280);
    // In the first second it may still come.
    assert_eq!(faults(&turns), Counts { silent: (silent - 30) * PICTURE as u64, ..Counts::default() });
}

#[test]
fn a_time_that_begins_anew_is_taken_as_it_is() {
    let mut rig = Rig::new();
    rig.broadcasts(1);
    for passed in [300, 60] {
        rig.steps(passed);
        // In the same connection.
        rig.tags = Some(Tags::new(rig.aac.config()));
        let turns = rig.steps(180);
        assert!(turns[30..].iter().all(|it| it.pictures.len() == 1 && is_heard(it)), "{passed}");
        assert_eq!(places(turns.last().unwrap()), [179 - rig.takes - DELAY], "{passed}");
        assert_eq!(last(&turns).late, 0, "{passed}");
    }
}
