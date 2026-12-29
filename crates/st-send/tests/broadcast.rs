//! The connection to restreamer, with one that does what the test wants. The time is tokio's own and costs none.

use std::future::pending;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use st_send::{Connection, Kind, Packet, Picture, Queue, Sound, Tag, Target, broadcast};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mood {
    Fine,
    /// It is not there.
    Refuses,
    Silent,
    /// It says yes, and closes the connection after 100 ms, as long as the last one is not gone.
    Taken,
    /// It takes nothing any more.
    Stuck,
}

#[derive(Default)]
struct Seen {
    mood: Option<Mood>,
    /// When, and how many connections there were at once then.
    connects: Vec<(u64, usize)>,
    open: usize,
    /// For each connection what it got.
    got: Vec<Vec<(Kind, u32)>>,
}

#[derive(Clone)]
struct Restreamer {
    seen: Arc<Mutex<Seen>>,
    start: Instant,
}

impl Restreamer {
    fn mood(&self) -> Mood {
        self.seen.lock().unwrap().mood.unwrap_or(Mood::Fine)
    }

    fn be(&self, mood: Mood) {
        self.seen.lock().unwrap().mood = Some(mood);
    }
}

impl Target for Restreamer {
    type Connection = Taking;
    type Error = &'static str;

    async fn connect(&self) -> Result<Taking, &'static str> {
        {
            let mut seen = self.seen.lock().unwrap();
            let open = seen.open;
            seen.connects.push((self.start.elapsed().as_millis() as u64, open));
        }
        match self.mood() {
            Mood::Refuses => return Err("nobody is there"),
            Mood::Silent => pending().await,
            _ => {}
        }
        let mut seen = self.seen.lock().unwrap();
        seen.open += 1;
        seen.got.push(Vec::new());
        Ok(Taking { restreamer: self.clone(), number: seen.got.len() - 1, since: Instant::now() })
    }
}

struct Taking {
    restreamer: Restreamer,
    number: usize,
    since: Instant,
}

impl Connection for Taking {
    type Error = &'static str;

    async fn send(&mut self, tag: &Tag) -> Result<(), &'static str> {
        match self.restreamer.mood() {
            Mood::Taken if self.since.elapsed() >= Duration::from_millis(100) => return Err("closed"),
            Mood::Stuck => pending().await,
            _ => {}
        }
        self.restreamer.seen.lock().unwrap().got[self.number].push((tag.kind, tag.ms));
        Ok(())
    }
}

impl Drop for Taking {
    fn drop(&mut self) {
        self.restreamer.seen.lock().unwrap().open -= 1;
    }
}

struct Rig {
    restreamer: Restreamer,
    wanted: watch::Sender<Option<u64>>,
    told: Arc<Mutex<Vec<(u64, u64, bool)>>>,
    queue: Arc<Queue>,
    /// There are no pictures any more, only sound.
    is_blind: Arc<AtomicBool>,
    task: JoinHandle<()>,
    encoder: JoinHandle<()>,
}

impl Rig {
    fn new() -> Self {
        let start = Instant::now();
        let restreamer = Restreamer { seen: Arc::default(), start };
        let (wanted, wants) = watch::channel(None);
        let (told, queue) = (Arc::<Mutex<Vec<_>>>::default(), Arc::<Queue>::default());
        let task = tokio::spawn({
            let (restreamer, queue, told) = (restreamer.clone(), Arc::clone(&queue), Arc::clone(&told));
            async move {
                let tell = |run, goes_out| {
                    told.lock().unwrap().push((start.elapsed().as_millis() as u64, run, goes_out));
                };
                broadcast(&restreamer, &[0x11, 0x90], &queue, wants, tell).await;
            }
        });
        let is_blind = Arc::<AtomicBool>::default();
        let encoder = tokio::spawn({
            let (queue, is_blind) = (Arc::clone(&queue), Arc::clone(&is_blind));
            async move {
                for slot in 1000..100_000 {
                    let is_key = queue.wants_key() || slot % 60 == 0;
                    let sets = [0, 0, 1, 0x67, 77, 0, 30, 0, 0, 1, 0x68, 0xee].as_slice();
                    let data = [if is_key { sets } else { &[] }, &[0, 0, 1, 0x65, 1]].concat();
                    queue.put(if is_blind.load(Ordering::Relaxed) {
                        Packet::Sound(Sound { at: slot * 1600, data: vec![1; 9] })
                    } else {
                        Packet::Picture(Picture { slot, is_key, data })
                    });
                    sleep(Duration::from_millis(33)).await;
                }
            }
        });
        Self { restreamer, wanted, told, queue, is_blind, task, encoder }
    }

    async fn pass(&self, ms: u64) {
        sleep(Duration::from_millis(ms)).await;
    }

    /// What was said, without the time.
    fn told(&self) -> Vec<(u64, bool)> {
        self.told.lock().unwrap().iter().map(|(_, run, goes_out)| (*run, *goes_out)).collect()
    }

    fn connects(&self) -> Vec<u64> {
        self.restreamer.seen.lock().unwrap().connects.iter().map(|(ms, _)| *ms).collect()
    }

    fn open(&self) -> usize {
        self.restreamer.seen.lock().unwrap().open
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.encoder.abort();
        self.task.abort();
        // Never two at once.
        let seen = self.restreamer.seen.lock().unwrap();
        assert!(seen.connects.iter().all(|(_, open)| *open == 0), "{:?}", seen.connects);
    }
}

#[tokio::test(start_paused = true)]
async fn it_goes_out_for_as_long_as_it_is_wanted() {
    let rig = Rig::new();
    rig.pass(500).await;
    assert_eq!((rig.connects(), rig.told()), (vec![], vec![]), "nobody wanted it");

    rig.wanted.send(Some(7)).unwrap();
    rig.pass(290).await;
    assert_eq!((rig.connects(), rig.told()), (vec![500], vec![]), "restreamer can still say no");
    rig.pass(100).await;
    assert_eq!(rig.told(), [(7, true)]);
    rig.pass(5000).await;
    assert_eq!((rig.told(), rig.open()), (vec![(7, true)], 1), "it is said once");
    let first: Vec<_> = rig.restreamer.seen.lock().unwrap().got[0][..4].into();
    assert_eq!(first, [(Kind::Picture, 0), (Kind::Sound, 0), (Kind::Picture, 0), (Kind::Picture, 33)]);

    rig.wanted.send(None).unwrap();
    rig.pass(1).await;
    assert_eq!((rig.open(), rig.told()), (0, vec![(7, true)]), "a wanted end is no outage");
    // Nothing more is put into the queue, so nothing is left out for want of room.
    rig.pass(5000).await;
    assert_eq!(rig.queue.left_out(), 0);

    rig.wanted.send(Some(8)).unwrap();
    rig.pass(400).await;
    assert_eq!(rig.told(), [(7, true), (8, true)]);
    // The next one begins without a pause between them.
    rig.wanted.send(Some(9)).unwrap();
    rig.pass(400).await;
    assert_eq!((rig.told().last(), rig.open()), (Some(&(9, true)), 1));
}

#[tokio::test(start_paused = true)]
async fn an_outage_is_said_and_it_connects_again() {
    let rig = Rig::new();
    rig.wanted.send(Some(1)).unwrap();
    rig.pass(1000).await;
    assert_eq!(rig.told(), [(1, true)]);

    rig.restreamer.be(Mood::Taken);
    rig.pass(40).await;
    assert_eq!((rig.told(), rig.open()), (vec![(1, true), (1, false)], 0));
    // Each new one is let in and thrown out again.
    rig.pass(4000).await;
    assert!(rig.told()[2..].iter().all(|told| *told == (1, false)), "{:?}", rig.told());
    assert!(rig.connects().len() >= 4, "{:?}", rig.connects());

    rig.restreamer.be(Mood::Fine);
    rig.pass(1500).await;
    assert_eq!(rig.told().last(), Some(&(1, true)));
    // The times begin at 0 again.
    let last = rig.restreamer.seen.lock().unwrap().got.last().unwrap()[..3].to_vec();
    assert_eq!(last, [(Kind::Picture, 0), (Kind::Sound, 0), (Kind::Picture, 0)]);
}

#[tokio::test(start_paused = true)]
async fn what_is_made_in_an_outage_was_not_too_much_for_the_connection() {
    let rig = Rig::new();
    rig.wanted.send(Some(1)).unwrap();
    rig.pass(1000).await;
    rig.restreamer.be(Mood::Taken);
    rig.pass(40).await;
    assert_eq!(rig.told(), [(1, true), (1, false)]);
    rig.restreamer.be(Mood::Silent);
    rig.pass(5000).await;
    assert_eq!(rig.queue.left_out(), 0);
}

#[tokio::test(start_paused = true)]
async fn another_broadcast_does_not_wait_for_the_next_try() {
    let rig = Rig::new();
    rig.restreamer.be(Mood::Refuses);
    for run in 1..=10 {
        rig.wanted.send(Some(run)).unwrap();
        rig.pass(500).await;
    }
    assert_eq!(rig.connects(), (0..10).map(|n| 500 * n).collect::<Vec<_>>());
    assert_eq!(rig.told(), (1..=10).map(|run| (run, false)).collect::<Vec<_>>());
    // An end in the pause is the end.
    rig.wanted.send(None).unwrap();
    rig.pass(5000).await;
    assert_eq!((rig.connects().len(), rig.told().len()), (10, 10));
}

#[tokio::test(start_paused = true)]
async fn without_pictures_nothing_goes_out() {
    let rig = Rig::new();
    rig.wanted.send(Some(1)).unwrap();
    rig.pass(1000).await;
    assert_eq!(rig.told(), [(1, true)]);
    rig.is_blind.store(true, Ordering::Relaxed);
    rig.pass(1900).await;
    assert_eq!(rig.told(), [(1, true)]);
    rig.pass(200).await;
    assert_eq!((rig.told(), rig.open()), (vec![(1, true), (1, false)], 0));
    // The next connection waits for a picture as well.
    rig.pass(10_000).await;
    assert!(rig.told()[2..].iter().all(|told| *told == (1, false)), "{:?}", rig.told());

    rig.is_blind.store(false, Ordering::Relaxed);
    rig.pass(1500).await;
    assert_eq!((rig.told().last(), rig.open()), (Some(&(1, true)), 1));
}

#[tokio::test(start_paused = true)]
async fn it_does_not_wait_for_ever() {
    let rig = Rig::new();
    rig.restreamer.be(Mood::Refuses);
    rig.wanted.send(Some(1)).unwrap();
    rig.pass(2500).await;
    assert_eq!((rig.connects(), rig.told()), (vec![0, 1000, 2000], vec![(1, false); 3]));

    // The next try hears nothing for five seconds.
    rig.restreamer.be(Mood::Silent);
    rig.pass(5000).await;
    assert_eq!(rig.told().len(), 3);
    rig.pass(600).await;
    assert_eq!(rig.told().len(), 4);

    rig.restreamer.be(Mood::Fine);
    rig.pass(2000).await;
    assert_eq!(rig.told().last(), Some(&(1, true)));
    rig.restreamer.be(Mood::Stuck);
    rig.pass(1900).await;
    assert_eq!((rig.told().last(), rig.open()), (Some(&(1, true)), 1));
    rig.pass(200).await;
    assert_eq!((rig.told().last(), rig.open()), (Some(&(1, false)), 0));
}

#[tokio::test(start_paused = true)]
async fn it_ends_with_the_one_who_wants_it() {
    for wanted in [None, Some(1)] {
        let mut rig = Rig::new();
        rig.wanted.send(wanted).unwrap();
        rig.pass(1000).await;
        let (other, _) = watch::channel(None);
        drop(std::mem::replace(&mut rig.wanted, other));
        rig.pass(1).await;
        assert!(rig.task.is_finished(), "{wanted:?}");
        assert_eq!(rig.open(), 0);
    }
}
