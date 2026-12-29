use st_api::{Command, OnAir, OnArgs, Switch};
use st_core::News;

use crate::{Bench, DECK, PAGE, broadcast};

/// Whether it is wanted, who said so, since when, and how it stands.
fn air(bench: &Bench) -> (bool, Option<&str>, Option<u64>, OnAir) {
    let air = &bench.state().broadcast;
    (air.on, air.by.as_deref(), air.since_ms, air.state)
}

#[test]
fn a_wanted_end_and_an_outage_are_told_apart() {
    let mut bench = Bench::new();
    assert_eq!(air(&bench), (false, None, None, OnAir::Off));
    let began = Some(bench.now.wall_ms);
    bench.deck(&broadcast(true));
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Connecting));
    bench.wait(900).connected(true);
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Live));
    bench.wait(60_000).connected(false);
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Retrying), "an outage");
    bench.wait(2_000).connected(true);
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Live));
    bench.ask(PAGE, &broadcast(false)).unwrap();
    assert_eq!(air(&bench), (false, Some(PAGE), Some(bench.now.wall_ms), OnAir::Off), "a wanted end");
}

#[test]
fn the_same_again_does_no_harm() {
    let mut bench = Bench::new();
    let began = Some(bench.now.wall_ms);
    bench.deck(&broadcast(true)).connected(true).wait(5_000);
    let rev = bench.state().rev;
    assert_eq!(bench.ask(PAGE, &broadcast(true)).unwrap().rev, rev);
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Live));
}

#[test]
fn one_button_can_do_both() {
    let mut bench = Bench::new();
    let toggle = Command::Broadcast(OnArgs { on: Switch::TOGGLE });
    assert!(bench.deck(&toggle).state().broadcast.on);
    assert!(!bench.deck(&toggle).state().broadcast.on);
}

/// The connection takes a moment to end, and what it still says is not about the next broadcast.
#[test]
fn the_connection_of_an_ended_broadcast_does_not_count() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).connected(true);
    let run = bench.streamer.wanted().broadcast.run;
    let late = |is_connected| News::Connected { run, is_connected };
    bench.deck(&broadcast(false)).hear(late(true));
    assert_eq!(bench.state().broadcast.state, OnAir::Off);
    bench.deck(&broadcast(true)).hear(late(true));
    assert_eq!(bench.state().broadcast.state, OnAir::Connecting);
    bench.connected(true).hear(late(false));
    assert_eq!(bench.state().broadcast.state, OnAir::Live);
}

#[test]
fn it_says_where_every_broadcast_goes() {
    let mut bench = Bench::new();
    assert_eq!(bench.state().broadcast.to, None, "nobody has said it");
    bench.hear(News::GoesTo("127.0.0.1:1234".into()));
    for on in [true, false, true] {
        assert_eq!(bench.deck(&broadcast(on)).state().broadcast.to.as_deref(), Some("127.0.0.1:1234"));
    }
}
