//! The player with a film that decodes nothing and remembers what it got.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use st_beside::back::{Back, Comes, Counts};
use st_beside::written::Written;
use st_final::{DELAY, Film, GONE, News, Player, Screen, WAITING};
use st_send::{Packet, Picture};

const SOON: Duration = Duration::from_secs(10);

/// Each picture that a film got, by its last byte, and when it is to be seen.
#[derive(Default)]
struct Cinema {
    got: Mutex<Vec<(u8, Option<i64>)>>,
    films: AtomicUsize,
    /// How many of them are over.
    over: AtomicUsize,
    lookers: AtomicUsize,
    hangs: AtomicBool,
}

struct Pretended(Arc<Cinema>);

impl Film for Pretended {
    fn decode(&mut self, data: &[u8], due: Option<i64>) -> anyhow::Result<Option<String>> {
        while self.0.hangs.load(Ordering::Acquire) {
            sleep(Duration::from_millis(5));
        }
        let last = *data.last().unwrap();
        self.0.got.lock().unwrap().push((last, due));
        match last {
            200 => Ok(Some("a part of it did not come".into())),
            201 => anyhow::bail!("the card is lost"),
            _ => Ok(None),
        }
    }

    fn lookers(&self) -> usize {
        self.0.lookers.load(Ordering::Acquire)
    }
}

impl Drop for Pretended {
    fn drop(&mut self) {
        self.0.over.fetch_add(1, Ordering::AcqRel);
    }
}

fn cinema(lookers: usize) -> (Arc<Cinema>, Screen) {
    let cinema = Arc::new(Cinema { lookers: lookers.into(), ..Cinema::default() });
    let theirs = Arc::clone(&cinema);
    let open = move || {
        theirs.films.fetch_add(1, Ordering::AcqRel);
        Ok(Pretended(Arc::clone(&theirs)))
    };
    (cinema, Screen::start(open).unwrap())
}

fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let begins = Instant::now();
    while !is_so() {
        assert!(begins.elapsed() < SOON, "{what}");
        sleep(Duration::from_millis(2));
    }
}

/// A slot in which this came, and which begins at `due`.
fn turn(player: &mut Player, due: i64, news: impl IntoIterator<Item = News>) -> Back {
    player.hear(0, news.into_iter());
    player.turn(due)
}

/// The picture of a slot, with this as its last byte.
fn picture(slot: i64, last: u8) -> News {
    let data = vec![0, 0, 0, 1, 0x65, last];
    let packet = Packet::Picture(Picture { slot, is_key: slot % 60 == 0, data });
    News::Written(Written { run: None, packet })
}

#[test]
fn whoever_looks_sees_each_picture_in_its_time() {
    let (cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    let due = |slot: i64| slot * 100;
    for slot in 0..20 {
        let back = turn(&mut player, due(slot), [picture(slot, slot as u8)]);
        let (comes, length) = if slot < DELAY { (Comes::No, 0) } else { (Comes::FromEngine, 1600) };
        assert_eq!((back.since_ms, back.at_ns), (7, due(slot)));
        assert_eq!((back.comes, back.sound.len()), (comes, length), "{slot}");
        assert_eq!(back.counts, Counts { pictures: (slot - DELAY + 1).max(0) as u64, ..Counts::default() });
    }
    let got = || cinema.got.lock().unwrap().clone();
    until("they do not come", || got().len() == 20 - DELAY as usize);
    assert_eq!(got(), (DELAY..20).map(|slot| ((slot - DELAY) as u8, Some(due(slot)))).collect::<Vec<_>>());
    assert_eq!(cinema.films.load(Ordering::Acquire), 1);
    assert!(player.is_well());
}

#[test]
fn nobody_decodes_for_nobody_and_who_comes_later_sees_it_at_once() {
    let (cinema, screen) = cinema(0);
    let mut player = Player::new(7, screen);
    let got = || cinema.got.lock().unwrap().clone();
    for slot in 0..20 {
        turn(&mut player, slot, [picture(slot, slot as u8)]);
        // Somebody can look only when there is a film, so the first picture makes one.
        until("there is no film", || slot < DELAY || cinema.films.load(Ordering::Acquire) == 1);
        sleep(Duration::from_millis(5));
    }
    assert!(got().len() < 10, "{:?}", got());
    cinema.lookers.store(1, Ordering::Release);
    sleep(Duration::from_millis(300));
    cinema.got.lock().unwrap().clear();
    turn(&mut player, 7, [picture(20, 20)]);
    until("the picture does not come", || got().len() == 15);
    // All since the key picture, and only the last one is seen.
    let expected: Vec<_> = (0..14).map(|n| (n, None)).chain([(14, Some(7))]).collect();
    assert_eq!(got(), expected);
}

#[test]
fn when_nothing_comes_any_more_the_film_is_over() {
    let (cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    for slot in 0..10 {
        turn(&mut player, slot, [picture(slot, 0)]);
    }
    // The last one was seen so much later.
    let last = 9 + DELAY + GONE;
    let comes: Vec<_> = (10..=last).map(|slot| turn(&mut player, slot, []).comes).collect();
    assert_eq!(comes.iter().filter(|it| **it == Comes::No).count(), 1, "the last one: {comes:?}");
    until("it is still seen", || cinema.over.load(Ordering::Acquire) == 1);
    // The engine is there again.
    for slot in last + 1..last + 30 {
        let news = [News::Engine].into_iter().filter(|_| slot == last + 1);
        turn(&mut player, slot, news.chain([picture(slot * 60, 1)]));
    }
    until("there is no new one", || cinema.films.load(Ordering::Acquire) == 2);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Whoever looks for what was wrong reads only the warnings.
#[test]
fn only_an_output_that_goes_away_is_a_warning() {
    let log = Log::default();
    let to = log.clone();
    let subscriber =
        tracing_subscriber::fmt().with_ansi(false).without_time().with_writer(move || to.clone()).finish();
    tracing::subscriber::with_default(subscriber, || {
        let (_cinema, screen) = cinema(1);
        let mut player = Player::new(7, screen);
        for slot in 0..DELAY + GONE + 5 {
            turn(&mut player, slot, [picture(slot, 0)].into_iter().filter(|_| slot == 0));
        }
    });
    let said = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    for (level, what) in
        [("INFO", "the output is what the engine writes"), ("WARN", "nothing of the output comes")]
    {
        let line = said.lines().find(|it| it.contains(what)).unwrap_or_else(|| panic!("{what}: {said}"));
        assert!(line.trim_start().starts_with(level), "{line}");
    }
}

#[test]
fn what_the_film_says_is_counted_and_its_end_is_told() {
    let (cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    let second = 1_000_000_000;
    for (slot, byte) in (0..).zip([0, 200, 200, 1]) {
        turn(&mut player, second * slot, [picture(slot, byte)]);
    }
    for slot in 4..14 {
        let back = turn(&mut player, second * slot, []);
        // They are shown from the sixth slot on, and the turn after that knows what was wrong.
        let (damaged, fault_at_ms) = [(0, 0), (1, 8_000), (2, 9_000)][(slot - 7).clamp(0, 2) as usize];
        assert_eq!((back.counts.damaged, back.fault_at_ms), (damaged, fault_at_ms), "{slot}");
        let shown = (slot - DELAY + 1).clamp(0, 4);
        until("it does not come", || cinema.got.lock().unwrap().len() as i64 == shown);
        sleep(Duration::from_millis(20));
    }
    turn(&mut player, second * 14, [picture(20, 201)]);
    assert!(player.is_well());
    for slot in 0..DELAY {
        turn(&mut player, slot, []);
    }
    until("nobody says that the card is lost", || !player.is_well());
}

#[test]
fn what_is_decoded_again_is_not_counted_again() {
    let (cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    let got = || cinema.got.lock().unwrap().len();
    for slot in 0..10 {
        turn(&mut player, slot, [picture(slot, if slot == 1 { 200 } else { 0 })]);
    }
    until("they do not come", || got() as i64 == 10 - DELAY);
    // Everybody leaves, and somebody comes.
    cinema.lookers.store(0, Ordering::Release);
    sleep(Duration::from_millis(300));
    turn(&mut player, 10, [picture(10, 0)]);
    cinema.lookers.store(1, Ordering::Release);
    sleep(Duration::from_millis(300));
    cinema.got.lock().unwrap().clear();
    turn(&mut player, 11, [picture(11, 0)]);
    until("they do not come again", || got() as i64 == 12 - DELAY);
    sleep(Duration::from_millis(50));
    assert_eq!(turn(&mut player, 12, []).counts.damaged, 1);
}

#[test]
fn slots_that_were_missed_have_their_turns() {
    let (cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    for slot in 0..10 {
        turn(&mut player, slot, [picture(slot, 0)]);
    }
    player.hear(20, (10..31).map(|slot| picture(slot, 0)));
    let backs: Vec<_> = (10..31).map(|slot| player.turn(slot)).collect();
    let counts = Counts { pictures: 31 - DELAY as u64, unseen: 20, ..Counts::default() };
    assert_eq!(backs.last().unwrap().counts, counts);
    until("they do not come", || cinema.got.lock().unwrap().len() as i64 == 31 - DELAY);
}

#[test]
fn it_is_known_when_the_last_slot_was_missed() {
    let (_cinema, screen) = cinema(1);
    let mut player = Player::new(7, screen);
    let ms = 1_000_000;
    let mut turns = |missed, dues: &[i64]| {
        player.hear(missed, std::iter::empty());
        dues.iter().map(|due| player.turn(due * ms).unseen_at_ms).collect::<Vec<_>>()
    };
    assert_eq!(turns(0, &[10]), [0]);
    assert_eq!(turns(2, &[20, 30, 40]), [20, 30, 30], "it has time for the last one");
    assert_eq!(turns(0, &[50]), [30]);
    assert_eq!(turns(1, &[60, 70]), [60, 60]);
}

#[test]
fn a_film_that_hangs_is_told_and_holds_nobody_up() {
    let (cinema, mut screen) = cinema(1);
    cinema.hangs.store(true, Ordering::Release);
    let one = || vec![Arc::new(Picture { slot: 0, is_key: true, data: vec![1] })];
    let begins = Instant::now();
    let mut given = 0;
    while screen.looks() {
        screen.show(one(), 1, 0);
        given += 1;
        assert!(given < 1000, "it takes them without an end");
    }
    assert_eq!(given, WAITING);
    assert!(begins.elapsed() < Duration::from_secs(1));
    assert!(screen.is_well(SOON));
    until("it does not hang", || !screen.is_well(Duration::from_millis(50)));
    cinema.hangs.store(false, Ordering::Release);
    until("it does not go on", || screen.looks() && screen.is_well(Duration::from_millis(50)));
    assert_eq!(screen.damaged(), 0);
}
