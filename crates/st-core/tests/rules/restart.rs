use st_api::OnAir;
use st_api::SourceId::{Post, Pre, Pro, Unknown};
use st_core::{News, Streamer, Wanted};

use crate::{Bench, DECK, broadcast, cut_to, record, setup};

/// What a restart finds on the disk.
fn stored(bench: &Bench) -> Wanted {
    let text = serde_json::to_string(&bench.streamer.wanted()).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_restart_in_a_service_goes_on_with_all_of_it() {
    let mut bench = Bench::new();
    let began = bench.now;
    bench.deck(&broadcast(true)).hear(News::Connected(true)).deck(&cut_to(Pro)).wait(60_000);
    let again = Bench::with(stored(&bench));
    assert_eq!(again.both(), (Pro, Pre));
    let state = again.state();
    assert_eq!((state.broadcast.on, state.broadcast.by.as_deref()), (true, Some(DECK)));
    assert_eq!((state.broadcast.since_ms, state.broadcast.state), (Some(began), OnAir::Connecting));
    assert!(state.recording.on);
    assert_eq!(again.streamer.wanted(), bench.streamer.wanted());
}

#[test]
fn an_end_that_was_set_holds_over_a_restart() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&cut_to(Pro)).deck(&cut_to(Post));
    let end = bench.now + 30_000;
    let wanted = stored(&bench);
    let early = Streamer::new(setup(), wanted.clone(), end - 1);
    assert_eq!(early.state().recording.ends_at_ms, Some(end));
    let late = Streamer::new(setup(), wanted, end);
    assert!(!late.state().recording.on);
}

#[test]
fn off_by_hand_stays_off_over_a_restart() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&cut_to(Pro)).deck(&record(false));
    let mut again = Bench::with(stored(&bench));
    assert!(!again.wait(1_000).state().recording.on);
}

#[test]
fn a_file_that_makes_no_sense_gives_the_usual_start() {
    let of = |program, preview| Wanted { program, preview, ..Wanted::default() };
    for wanted in [of(Pro, Pro), of(Unknown, Pre), of(Pre, Unknown)] {
        assert_eq!(Bench::with(wanted.clone()).both(), (Pre, Pro), "{wanted:?}");
    }
    let short = r#"{"program":"post","preview":"pre","broadcast":false,"recording":false}"#;
    assert_eq!(Bench::with(serde_json::from_str(short).unwrap()).both(), (Post, Pre));
}
