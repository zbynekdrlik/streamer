use st_api::SourceId::{Post, Pre, Pro, Unknown};
use st_api::{AlertCode, MAX_FADE_MS, OnAir};
use st_core::{Setup, Streamer, Wanted};

use crate::{Bench, DECK, broadcast, cut_to, fade_to, record, setup};

/// What a restart finds on the disk.
fn stored(bench: &Bench) -> Wanted {
    let text = serde_json::to_string(&bench.streamer.wanted()).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_restart_in_a_service_goes_on_with_all_of_it() {
    let mut bench = Bench::new();
    let began = bench.now.wall_ms;
    bench.deck(&broadcast(true)).connected(true).deck(&cut_to(Pro)).wait(60_000);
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
    let set = bench.now.wall_ms;
    let mut early = Bench::at(stored(&bench), set + 20_000);
    assert_eq!(early.state().recording.ends_at_ms, Some(set + 30_000));
    assert!(early.wait(9_999).state().recording.on);
    assert!(!early.wait(1).state().recording.on);
    assert!(!Bench::at(stored(&bench), set + 30_000).state().recording.on);
    // The clock of the computer is not right yet.
    let mut wrong = Bench::at(stored(&bench), set - 3_600_000);
    assert!(wrong.wait(29_999).state().recording.on);
    assert!(!wrong.wait(1).state().recording.on);
}

#[test]
fn who_asked_and_what_comes_late_hold_over_a_restart() {
    let mut bench = Bench::new();
    bench.deck(&record(true)).deck(&broadcast(true)).recorded(Some("a.mkv"));
    let mut again = Bench::with(stored(&bench));
    assert_eq!(again.state().recording.by.as_deref(), Some(DECK));
    let before = bench.streamer.wanted();
    again.deck(&record(false)).deck(&record(true)).deck(&broadcast(false)).deck(&broadcast(true));
    let after = again.streamer.wanted();
    assert!(after.recording.run > before.recording.run && after.broadcast.run > before.broadcast.run);
}

#[test]
fn off_by_hand_stays_off_over_a_restart() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&cut_to(Pro)).deck(&record(false));
    let mut again = Bench::with(stored(&bench));
    assert!(!again.wait(1_000).state().recording.on);
}

/// PRO is only where a person has put it.
#[test]
fn the_first_start_has_pro_nowhere() {
    assert_eq!(Bench::with(Wanted::default()).both(), (Pre, Post));
}

#[test]
fn a_file_that_makes_no_sense_gives_the_usual_start() {
    let of = |program, preview| Wanted { program, preview, ..Wanted::default() };
    for wanted in [of(Pro, Pro), of(Unknown, Pre), of(Pre, Unknown)] {
        let bench = Bench::with(wanted.clone());
        assert_eq!(bench.both(), (Pre, Post), "{wanted:?}");
        assert!(bench.state().alerts.iter().any(|a| a.code == AlertCode::Forgotten), "{wanted:?}");
    }
    let short = r#"{"program":"post","preview":"pre","broadcast":{"on":true}}"#;
    let bench = Bench::with(serde_json::from_str(short).unwrap());
    assert_eq!((bench.both(), bench.state().broadcast.on), ((Post, Pre), true));
    assert_eq!(bench.state().alerts, []);
    for text in ["{}", r#"{"program":"post"}"#, r#"{"preview":"post"}"#] {
        assert!(serde_json::from_str::<Wanted>(text).is_err(), "it does not say what was on: {text}");
    }
}

/// A wrong number in the settings must not make every fade fail.
#[test]
fn a_fade_that_is_too_long_in_the_settings_is_as_long_as_can_be() {
    let bench = Bench::new();
    let mut streamer = Streamer::new(Setup { fade_ms: 20_000, ..setup() }, Wanted::default(), bench.now);
    assert_eq!(streamer.state().fade_ms, MAX_FADE_MS);
    streamer.apply(&fade_to(Pro), DECK, bench.now).unwrap();
    assert_eq!(streamer.state().transition.duration_ms, MAX_FADE_MS);
}
