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
    let began = Some(bench.now);
    bench.deck(&broadcast(true));
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Connecting));
    bench.wait(900).hear(News::Connected(true));
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Live));
    bench.wait(60_000).hear(News::Connected(false));
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Retrying), "an outage");
    bench.wait(2_000).hear(News::Connected(true));
    assert_eq!(air(&bench), (true, Some(DECK), began, OnAir::Live));
    bench.ask(PAGE, &broadcast(false)).unwrap();
    assert_eq!(air(&bench), (false, Some(PAGE), Some(bench.now), OnAir::Off), "a wanted end");
}

#[test]
fn the_same_again_does_no_harm() {
    let mut bench = Bench::new();
    let began = Some(bench.now);
    bench.deck(&broadcast(true)).hear(News::Connected(true)).wait(5_000);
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

/// The connection takes a moment to end, and the next broadcast begins anew.
#[test]
fn the_connection_of_an_ended_broadcast_does_not_count() {
    let mut bench = Bench::new();
    bench
        .deck(&broadcast(true))
        .hear(News::Connected(true))
        .deck(&broadcast(false))
        .hear(News::Connected(true));
    assert_eq!(bench.state().broadcast.state, OnAir::Off);
    bench.deck(&broadcast(true));
    assert_eq!(bench.state().broadcast.state, OnAir::Connecting);
}
