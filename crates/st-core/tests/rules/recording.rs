use st_api::SourceId::{Post, Pre, Pro, Test};
use st_api::Writing;
use st_core::News;

use crate::{Bench, DECK, broadcast, cut_to, fade_to, record};

/// A service as it goes: the broadcast begins with PRE, then PRO.
fn service() -> Bench {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).connected(true).deck(&cut_to(Pro));
    bench
}

fn is_on(bench: &Bench) -> bool {
    bench.state().recording.on
}

fn end(bench: &Bench) -> Option<u64> {
    bench.state().recording.ends_at_ms
}

#[test]
fn it_begins_with_pro_during_a_broadcast() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true));
    assert!(!is_on(&bench), "PRE is not recorded");
    bench.deck(&fade_to(Pro));
    assert!(is_on(&bench));
    assert_eq!((bench.state().recording.by.as_deref(), end(&bench)), (None, None), "by the rule");
}

#[test]
fn it_begins_with_a_broadcast_of_pro() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Pro));
    assert!(!is_on(&bench), "nothing is broadcast");
    assert!(is_on(bench.deck(&broadcast(true))));
}

#[test]
fn a_test_is_not_recorded() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Test)).deck(&broadcast(true));
    assert!(!is_on(&bench));
}

#[test]
fn it_says_since_when_it_runs() {
    let since = |bench: &Bench| bench.state().recording.since_ms;
    let mut bench = Bench::new();
    bench.deck(&broadcast(true));
    assert_eq!(since(&bench), None);
    let began = bench.wait(5000).now.wall_ms;
    bench.deck(&cut_to(Pro));
    assert_eq!(since(&bench), Some(began));
    bench.wait(60_000).deck(&cut_to(Post)).wait(10_000).deck(&record(true));
    assert_eq!((since(&bench), end(&bench)), (Some(began), None), "it is the same one");
    bench.deck(&record(false));
    assert_eq!(since(&bench), None);
    let again = bench.wait(1000).now.wall_ms;
    bench.deck(&record(true));
    assert_eq!(since(&bench), Some(again));
}

#[test]
fn it_ends_half_a_minute_after_post() {
    let mut bench = service();
    bench.wait(3_600_000).deck(&fade_to(Post));
    assert_eq!(end(&bench), Some(bench.now.wall_ms + 30_000));
    assert!(is_on(bench.wait(29_999)));
    assert!(!is_on(bench.wait(1)));
    assert_eq!((end(&bench), bench.state().recording.by.as_deref()), (None, None));
}

#[test]
fn it_ends_half_a_minute_after_a_broadcast_without_post() {
    let mut bench = service();
    bench.deck(&broadcast(false));
    assert_eq!(end(&bench), Some(bench.now.wall_ms + 30_000));
    assert!(!is_on(bench.wait(30_000)));
}

#[test]
fn the_earlier_end_counts() {
    let mut bench = service();
    bench.deck(&cut_to(Post));
    let first = end(&bench);
    bench.wait(10_000).deck(&broadcast(false));
    assert_eq!(end(&bench), first);
}

#[test]
fn an_outage_does_not_end_it() {
    let mut bench = service();
    bench.connected(false).wait(600_000);
    assert!(is_on(&bench));
    assert_eq!(end(&bench), None);
}

#[test]
fn pro_takes_the_end_back() {
    let mut bench = service();
    bench.deck(&cut_to(Post)).wait(10_000).deck(&cut_to(Pre));
    assert!(end(&bench).is_some(), "PRE does not");
    bench.deck(&cut_to(Pro));
    assert_eq!(end(&bench), None);
    assert!(is_on(bench.wait(60_000)));
}

#[test]
fn a_broadcast_that_comes_back_with_pro_takes_the_end_back() {
    let mut bench = service();
    bench.deck(&broadcast(false)).wait(10_000).deck(&broadcast(true));
    assert_eq!(end(&bench), None);
    assert!(is_on(&bench));
}

#[test]
fn by_hand_it_runs_without_a_broadcast_until_a_hand_ends_it() {
    let mut bench = Bench::new();
    bench.deck(&record(true));
    assert_eq!(bench.state().recording.by.as_deref(), Some(DECK));
    bench.deck(&cut_to(Pro)).deck(&cut_to(Post)).wait(600_000);
    assert!(is_on(&bench));
    bench.deck(&record(false));
    assert_eq!((is_on(&bench), bench.state().recording.by.as_deref()), (false, Some(DECK)));
}

/// Otherwise it would write until the disk is full.
#[test]
fn by_hand_it_ends_with_the_service_too() {
    let mut bench = Bench::new();
    bench.deck(&record(true)).deck(&broadcast(true)).deck(&cut_to(Pro));
    assert_eq!(bench.state().recording.by.as_deref(), Some(DECK), "it is the same recording");
    bench.deck(&cut_to(Post));
    assert!(!is_on(bench.wait(30_000)));
}

#[test]
fn off_by_hand_stays_off_until_pro_comes_anew() {
    let mut bench = service();
    bench.deck(&record(false)).wait(1_000).deck(&cut_to(Pro));
    assert!(!is_on(&bench), "PRO is on the air already");
    bench.deck(&cut_to(Pre)).deck(&cut_to(Pro));
    assert!(is_on(&bench));
}

#[test]
fn by_hand_the_end_is_taken_back() {
    let mut bench = service();
    bench.deck(&cut_to(Post)).wait(10_000).deck(&record(true));
    assert_eq!(end(&bench), None);
    assert!(is_on(bench.wait(60_000)));
}

#[test]
fn nothing_gets_an_end_that_does_not_run() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&cut_to(Post)).deck(&broadcast(false));
    assert_eq!((is_on(&bench), end(&bench)), (false, None));
}

#[test]
fn an_outage_does_not_begin_it_again() {
    let mut bench = service();
    bench.deck(&record(false)).connected(false).wait(5_000).connected(true);
    assert!(!is_on(&bench));
}

#[test]
fn a_broadcast_that_comes_back_without_pro_keeps_the_end() {
    let mut bench = service();
    bench.deck(&cut_to(Post));
    let first = end(&bench);
    bench.deck(&broadcast(false)).wait(10_000).deck(&broadcast(true)).deck(&cut_to(Pre));
    assert_eq!((is_on(&bench), end(&bench)), (true, first));
}

#[test]
fn pro_without_a_broadcast_keeps_the_end() {
    let mut bench = service();
    bench.deck(&cut_to(Post)).deck(&broadcast(false));
    let first = end(&bench);
    bench.wait(10_000).deck(&cut_to(Pro));
    assert_eq!((is_on(&bench), end(&bench)), (true, first));
}

#[test]
fn nobody_is_named_when_the_rule_ends_what_a_hand_began() {
    let mut bench = Bench::new();
    bench.deck(&record(true)).deck(&broadcast(true)).deck(&broadcast(false)).wait(30_000);
    assert_eq!((is_on(&bench), bench.state().recording.by.as_deref()), (false, None));
}

#[test]
fn a_clock_that_is_set_back_does_not_make_it_longer() {
    let mut bench = service();
    bench.deck(&cut_to(Post)).wait(10_000);
    bench.now.wall_ms -= 3_600_000;
    assert!(is_on(bench.wait(19_999)));
    assert!(!is_on(bench.wait(1)));
}

#[test]
fn the_state_says_what_is_really_written() {
    let mut bench = Bench::new();
    let written = |bench: &Bench| (bench.state().recording.state, bench.state().recording.file.clone());
    bench.recorded(Some("a.mkv"));
    assert_eq!(written(&bench), (Writing::Off, None), "nobody wants it");
    bench.deck(&record(true));
    assert_eq!(written(&bench), (Writing::Starting, None));
    bench.recorded(None);
    assert_eq!(written(&bench), (Writing::Failed, None));
    bench.recorded(Some("b.mkv"));
    assert_eq!(written(&bench), (Writing::Writing, Some("b.mkv".into())));
    bench.deck(&record(true));
    assert_eq!(written(&bench), (Writing::Writing, Some("b.mkv".into())), "the same again does no harm");
    let run = bench.streamer.wanted().recording.run;
    bench.deck(&record(false));
    assert_eq!(written(&bench), (Writing::Off, None));
    bench.deck(&record(true)).hear(News::Recorded { run, file: Some("b.mkv".into()) });
    assert_eq!(written(&bench), (Writing::Starting, None), "that was the one before");
}

#[test]
fn the_last_whole_file_is_said_until_the_next_one_is_whole() {
    let mut bench = Bench::new();
    let finished = |bench: &Bench| bench.state().recording.finished.clone();
    assert_eq!(finished(&bench), None);
    bench.deck(&record(true)).recorded(Some("a.mkv")).deck(&record(false));
    assert_eq!(finished(&bench), None, "its end is not on the disk yet");
    bench.hear(News::Finished("/disk/a.mkv".into()));
    bench.deck(&record(true)).recorded(Some("b.mkv"));
    assert_eq!(finished(&bench).unwrap(), "/disk/a.mkv");
    bench.hear(News::Finished("/disk/b.mkv".into()));
    assert_eq!(finished(&bench).unwrap(), "/disk/b.mkv");
}
