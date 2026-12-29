use st_api::SourceId::{Post, Pre, Pro, Unknown};
use st_api::{Command, ErrorCode, MAX_FADE_MS, Settings, Signal, TakeArgs, TransitionKind, Warning};
use st_core::{News, Refused};

use crate::{Bench, DECK, cut_to, fade_to, preview, take};

fn fade(duration_ms: u32) -> Command {
    Command::Take(TakeArgs { kind: TransitionKind::Fade, duration_ms: Some(duration_ms) })
}

#[test]
fn the_preview_changes_and_the_program_goes_on() {
    let mut bench = Bench::new();
    bench.deck(&preview(Post));
    assert_eq!(bench.both(), (Pre, Post));
}

#[test]
fn a_cut_changes_both_at_once() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Cut));
    assert_eq!(bench.both(), (Pro, Pre));
    let transition = bench.state().transition;
    assert_eq!((transition.active, transition.kind), (false, TransitionKind::Cut));
    bench.deck(&take(TransitionKind::Cut));
    assert_eq!(bench.both(), (Pre, Pro), "one press goes back");
}

#[test]
fn a_fade_lasts_as_long_as_the_settings_say() {
    let mut bench = Bench::new();
    let began = bench.now.wall_ms;
    bench.deck(&take(TransitionKind::Fade));
    assert_eq!(bench.both(), (Pro, Pre), "the new one is on the air from the first picture");
    let transition = bench.state().transition;
    assert_eq!((transition.active, transition.duration_ms), (true, 2000));
    assert_eq!((transition.from, transition.began_ms), (Some(Pre), Some(began)));
    assert!(bench.wait(1999).state().transition.active);
    let transition = bench.wait(1).state().transition;
    assert_eq!((transition.active, transition.from, transition.began_ms), (false, None, None));
    assert_eq!(
        (transition.kind, transition.duration_ms),
        (TransitionKind::Fade, 2000),
        "the last one is told"
    );
}

#[test]
fn the_length_of_a_fade_can_be_said() {
    let mut bench = Bench::new();
    bench.deck(&fade(MAX_FADE_MS));
    assert!(bench.wait(9_999).state().transition.active);
    assert!(!bench.wait(1).state().transition.active);
    assert_eq!(bench.ask(DECK, &fade(MAX_FADE_MS + 1)), Err(Refused::TooLong(10_001)));
    bench.deck(&fade(0));
    assert_eq!(bench.both(), (Pre, Pro));
    let transition = bench.state().transition;
    assert_eq!(
        (transition.active, transition.kind),
        (false, TransitionKind::Cut),
        "of no length it is a cut"
    );
    assert_eq!((transition.duration_ms, transition.from, transition.began_ms), (0, None, None));
}

#[test]
fn a_second_fade_waits_and_a_cut_ends_the_first() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Fade)).wait(500);
    let refused = bench.ask(DECK, &take(TransitionKind::Fade)).unwrap_err();
    assert_eq!((refused, refused.code()), (Refused::TransitionActive, ErrorCode::TransitionActive));
    assert_eq!(bench.ask(DECK, &fade_to(Post)), Err(Refused::TransitionActive));
    assert_eq!(bench.both(), (Pro, Pre));
    bench.deck(&fade_to(Pro));
    assert!(bench.state().transition.active, "the same button again does no harm");
    bench.deck(&take(TransitionKind::Cut));
    assert_eq!((bench.both(), bench.state().transition.active), ((Pro, Pre), false), "it does not go back");
}

#[test]
fn straight_to_the_air_during_a_fade_is_a_cut() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Fade)).wait(500).deck(&cut_to(Post));
    assert_eq!((bench.both(), bench.state().transition.active), ((Post, Pro), false));
}

#[test]
fn what_is_on_the_air_already_changes_nothing() {
    let mut bench = Bench::new();
    let rev = bench.state().rev;
    for command in [preview(Pre), cut_to(Pre), fade_to(Pre), preview(Pro)] {
        assert_eq!(bench.ask(DECK, &command).unwrap().rev, rev, "{command:?}");
        assert_eq!(bench.both(), (Pre, Pro), "{command:?}");
    }
}

#[test]
fn straight_to_the_air_puts_the_former_program_into_the_preview() {
    let mut bench = Bench::new();
    bench.deck(&fade_to(Post));
    assert_eq!(bench.both(), (Post, Pre));
    assert!(bench.state().transition.active);
}

#[test]
fn a_source_without_a_picture_goes_out_with_a_warning() {
    let mut bench = Bench::new();
    bench.hear(News::Signal(Pro, Signal::Lost));
    assert_eq!(bench.ask(DECK, &cut_to(Pro)).unwrap().warning, Some(Warning::NoSignal));
    assert_eq!(bench.ask(DECK, &cut_to(Pro)).unwrap().warning, None, "it was there already");
    assert_eq!(bench.ask(DECK, &cut_to(Pre)).unwrap().warning, None);
}

#[test]
fn what_a_newer_client_knows_is_refused() {
    let mut bench = Bench::new();
    for command in [preview(Unknown), cut_to(Unknown)] {
        let refused = bench.ask(DECK, &command).unwrap_err();
        assert_eq!((refused, refused.code()), (Refused::UnknownSource, ErrorCode::UnknownSource));
    }
    let refused = bench.ask(DECK, &take(TransitionKind::Unknown)).unwrap_err();
    assert_eq!((refused, refused.code()), (Refused::UnknownKind, ErrorCode::BadRequest));
    assert_eq!(bench.both(), (Pre, Pro));
}

#[test]
fn a_change_has_the_next_number_and_the_time() {
    let mut bench = Bench::new();
    let rev = bench.state().rev;
    bench.wait(700);
    assert_eq!(bench.state().rev, rev, "time alone changes nothing");
    let done = bench.ask(DECK, &preview(Post)).unwrap();
    assert_eq!((done.rev, bench.state().rev, bench.state().at_ms), (rev + 1, rev + 1, bench.now.wall_ms));
    assert!(!bench.streamer.step(bench.now));
}

#[test]
fn a_cut_to_what_is_on_the_air_ends_the_fade() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Fade)).wait(500).deck(&cut_to(Pro));
    assert_eq!((bench.both(), bench.state().transition.active), ((Pro, Pre), false));
}

/// Its clock is set right after the start, by an hour or by years.
#[test]
fn a_clock_that_is_set_back_stops_nothing() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Fade)).wait(1500);
    bench.now.wall_ms -= 3_600_000;
    assert!(bench.wait(499).state().transition.active);
    assert!(!bench.wait(1).state().transition.active);
    assert_eq!(bench.state().at_ms, bench.now.wall_ms);
    bench.deck(&take(TransitionKind::Fade));
    assert!(!bench.wait(2000).state().transition.active);
}

#[test]
fn the_settings_say_how_long_the_next_fade_takes() {
    let mut bench = Bench::new();
    bench.deck(&fade_to(Post));
    let rev = bench.state().rev;
    let settings = Settings { fade_ms: 500 };
    bench.streamer.change(&settings, DECK, bench.now).unwrap();
    assert_eq!((bench.state().fade_ms, bench.state().rev), (500, rev + 1));
    assert_eq!(bench.state().transition.duration_ms, 2000, "the one that runs stays as it is");
    let too_long = Settings { fade_ms: MAX_FADE_MS + 1 };
    assert_eq!(bench.streamer.change(&too_long, DECK, bench.now), Err(Refused::TooLong(10_001)));
    assert_eq!(bench.streamer.settings(), settings);
    bench.wait(2000).deck(&fade_to(Pre));
    assert_eq!(bench.state().transition.duration_ms, 500);
}
