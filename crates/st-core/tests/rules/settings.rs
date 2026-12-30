use st_api::SourceId::{Post, Pre, Pro, Test};
use st_api::{AlertCode, Command, ErrorCode, ReloadArgs, Settings, SettingsArgs, SourceId, State};
use st_core::{Refused, Wanted};

use crate::{Bench, DECK, PAGE, TOOL, broadcast, cut_to, fade_to, record};

const NONE: SettingsArgs =
    SettingsArgs { fade_ms: None, pre: None, post: None, tail_ms: None, keep_free_gb: None, sound_ms: None };

fn set(args: &SettingsArgs) -> Command {
    Command::Settings(args.clone())
}

fn reload(source: SourceId) -> Command {
    Command::Reload(ReloadArgs { source })
}

fn settings(state: &State) -> &Settings {
    state.settings.as_ref().unwrap()
}

#[test]
fn the_settings_say_how_long_the_next_fade_takes() {
    let mut bench = Bench::new();
    bench.deck(&fade_to(Post));
    let rev = bench.state().rev;
    bench.deck(&set(&SettingsArgs { fade_ms: Some(500), ..NONE }));
    assert_eq!((bench.state().fade_ms, bench.state().rev), (500, rev + 1));
    assert_eq!(bench.state().transition.duration_ms, 2000, "the one that runs stays as it is");
    bench.wait(2000).deck(&fade_to(Pre));
    assert_eq!(bench.state().transition.duration_ms, 500);
}

#[test]
fn only_what_is_named_is_changed_and_everybody_is_told() {
    let mut bench = Bench::new();
    let before = bench.streamer.settings().clone();
    let (pre, keep_free_gb) = (Some("https://presenter/pre".to_owned()), Some(7));
    bench.deck(&set(&SettingsArgs { pre: pre.clone(), keep_free_gb, ..NONE }));
    let right = Settings { pre: pre.unwrap(), keep_free_gb: 7, ..before };
    assert_eq!((settings(bench.state()), bench.streamer.settings()), (&right, &right));
    let rev = bench.state().rev;
    bench.deck(&set(&NONE)).deck(&set(&right.clone().into()));
    assert_eq!((bench.state().rev, settings(bench.state())), (rev, &right), "nothing is another one");
}

#[test]
fn what_cannot_be_is_refused_and_changes_nothing() {
    let mut bench = Bench::new();
    let before = bench.streamer.settings().clone();
    type Named = fn(u32) -> SettingsArgs;
    let numbers: [(&str, Named, u32, u32); 4] = [
        ("fadeMs", |n| SettingsArgs { fade_ms: Some(n), ..NONE }, 0, 10_000),
        ("tailMs", |n| SettingsArgs { tail_ms: Some(n), ..NONE }, 0, 600_000),
        ("keepFreeGb", |n| SettingsArgs { keep_free_gb: Some(n), ..NONE }, 1, 10_000),
        ("soundMs", |n| SettingsArgs { sound_ms: Some(n), ..NONE }, 65, 9000),
    ];
    for (field, args, least, most) in numbers {
        for value in least.checked_sub(1).into_iter().chain([most + 1]) {
            // With one that is well.
            let args = SettingsArgs { pre: Some("http://a/".into()), ..args(value) };
            let refused = bench.ask(DECK, &set(&args)).unwrap_err();
            assert_eq!(refused, Refused::OutOf { field, value, least, most });
            assert_eq!(refused.code(), ErrorCode::BadRequest);
            assert!(refused.to_string().contains(field), "{refused}");
        }
        assert_eq!(*bench.streamer.settings(), before);
        for value in [least, most] {
            bench.deck(&set(&args(value)));
        }
        bench.deck(&set(&before.clone().into()));
    }
}

#[test]
fn an_address_is_one_of_a_page() {
    let mut bench = Bench::new();
    let long = |length: usize| format!("http://{}", "a".repeat(length - 7));
    let good =
        ["", "http://10.77.9.5:8080/pre?x=1#y", "https://presenter.lan/ž", "http://[::1]/", &long(2000)];
    let wrong = [
        "presenter.lan/pre",
        "ftp://a/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "http://",
        "http:///pre",
        " http://a/",
        "http://a/b c",
        "http://a/\n",
        "http://a/\u{7}",
        &long(2001),
    ];
    type Named = fn(&str) -> SettingsArgs;
    let both: [(&str, Named); 2] = [
        ("pre", |it| SettingsArgs { pre: Some(it.into()), ..NONE }),
        ("post", |it| SettingsArgs { post: Some(it.into()), ..NONE }),
    ];
    for (field, args) in both {
        for it in good {
            bench.deck(&set(&args(it)));
        }
        for it in wrong {
            let refused = bench.ask(DECK, &set(&args(it))).unwrap_err();
            assert_eq!(
                (&refused, refused.code()),
                (&Refused::NoAddress(field), ErrorCode::BadRequest),
                "{it}"
            );
        }
    }
    let Settings { pre, post, .. } = bench.streamer.settings();
    assert_eq!([pre, post], [good[4]; 2]);
}

/// While people work the next press of the Stream Deck would do something else.
#[test]
fn a_tool_sets_nothing_during_a_service() {
    let mut bench = Bench::new();
    let address = SettingsArgs { pre: Some("http://a/".into()), ..NONE };
    bench.ask(TOOL, &set(&address)).unwrap();
    bench.ask(TOOL, &reload(Pre)).unwrap();
    bench.deck(&broadcast(true));
    let other = set(&SettingsArgs { sound_ms: Some(300), ..NONE });
    for command in [&other, &reload(Pre)] {
        assert_eq!(bench.ask(TOOL, command), Err(Refused::PeopleOnly));
    }
    assert_eq!((bench.streamer.settings().sound_ms, bench.streamer.reloads()), (65, [1, 0]));
    bench.ask(TOOL, &set(&address)).expect("that is no change");
    for client in [DECK, PAGE] {
        bench.ask(client, &other).unwrap();
        bench.ask(client, &reload(Pre)).unwrap();
    }
    assert_eq!((bench.streamer.settings().sound_ms, bench.streamer.reloads()), (300, [3, 0]));
}

#[test]
fn a_page_is_loaded_anew_when_there_is_one() {
    let mut bench = Bench::new();
    for source in SourceId::ALL.into_iter().chain([SourceId::Unknown]) {
        let refused = bench.ask(DECK, &reload(source)).unwrap_err();
        assert_eq!((&refused, refused.code()), (&Refused::NoPage, ErrorCode::BadRequest), "{source:?}");
    }
    let [pre, post] = ["http://a/", "http://b/"].map(|it| Some(it.to_owned()));
    bench.deck(&set(&SettingsArgs { pre, post, ..NONE }));
    let rev = bench.state().rev;
    bench.deck(&reload(Post)).deck(&reload(Pre)).deck(&reload(Post));
    assert_eq!((bench.streamer.reloads(), bench.state().rev), ([1, 2], rev), "no client sees anything of it");
    for source in [Pro, Test] {
        assert_eq!(bench.ask(DECK, &reload(source)), Err(Refused::NoPage));
    }
}

#[test]
fn the_recording_goes_on_as_long_as_the_settings_say() {
    let mut bench = Bench::new();
    bench.deck(&set(&SettingsArgs { tail_ms: Some(5000), ..NONE }));
    bench.deck(&broadcast(true)).deck(&cut_to(Pro)).wait(60_000).deck(&cut_to(Post));
    let end = bench.now.wall_ms + 5000;
    // The end that is known does not move.
    bench.deck(&set(&SettingsArgs { tail_ms: Some(0), ..NONE }));
    assert_eq!(bench.state().recording.ends_at_ms, Some(end));
    assert!(bench.wait(4999).state().recording.on);
    assert!(!bench.wait(1).state().recording.on);
    bench.deck(&record(true)).wait(1000).deck(&broadcast(false)).wait(0);
    assert!(!bench.state().recording.on, "it ends at once");
}

/// It is asked who works with it: the page of the settings tells nothing about what should be on the air.
#[test]
fn whoever_sets_something_up_has_not_looked_at_the_air() {
    let is_forgotten =
        |bench: &Bench| bench.state().alerts.iter().any(|alert| alert.code == AlertCode::Forgotten);
    let mut bench = Bench::with(Wanted { is_forgotten: true, ..Wanted::default() });
    assert!(is_forgotten(&bench));
    let pre = Some("http://a/".to_owned());
    bench.deck(&set(&SettingsArgs { pre, ..NONE })).deck(&reload(Pre));
    assert!(is_forgotten(&bench));
    bench.deck(&cut_to(Pre));
    assert!(!is_forgotten(&bench));
}
