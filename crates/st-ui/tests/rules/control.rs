use serde_json::{Value, json};
use st_api::SourceId::{self, Post, Pre, Pro, Test};
use st_api::TransitionKind::{Cut, Fade};
use st_api::{Command, State, Switch, TransitionKind};
use st_ui::control::{
    self, Hand, Key, Mood, Row, Shown, Side, broadcast, fade, film, keys, next, on_air, recording, turned,
};

pub const NOW: u64 = 1_798_000_000_000;

/// PRO goes out, POST is in the preview, and everything has a picture, but for what `other` says.
pub fn state(other: Value) -> State {
    let source = |id: &str| json!({"id": id, "name": id.to_uppercase(), "signal": "ok"});
    let sources = ["pre", "pro", "post", "test"].map(source);
    let mut state = json!({
        "api": 1, "version": "1", "box": "x", "rev": 1, "atMs": NOW, "program": "pro", "preview": "post",
        "transition": {"active": false, "kind": "fade", "durationMs": 2000}, "fadeMs": 2000,
        "sources": sources,
        "broadcast": {"on": false, "state": "off"}, "recording": {"on": false, "state": "off"}, "alerts": [],
    });
    state.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
    serde_json::from_value(state).unwrap()
}

pub fn with_signal(source: usize, signal: &str, other: Value) -> State {
    let mut state = state(other);
    state.sources[source].signal = serde_json::from_value(json!(signal)).unwrap();
    state
}

fn key(source: SourceId, name: &str, side: Option<Side>, note: &'static str) -> Key {
    Key { source, name: name.into(), side, note }
}

#[test]
fn each_key_says_where_its_picture_is() {
    let expected = [
        key(Pre, "PRE", None, "pred začiatkom"),
        key(Pro, "PRO", Some(Side::Program), "v programe"),
        key(Post, "POST", Some(Side::Preview), "v náhľade"),
    ];
    assert_eq!(keys(&state(json!({}))), expected);
    let expected = [
        key(Pre, "PRE", Some(Side::Program), "v programe"),
        key(Pro, "PRO", Some(Side::Preview), "v náhľade"),
        key(Post, "POST", None, "po skončení"),
    ];
    assert_eq!(keys(&state(json!({"program": "pre", "preview": "pro"}))), expected);
    let strih = keys(&state(json!({"program": "pre", "preview": "post"})))[1].clone();
    assert_eq!(strih, key(Pro, "PRO", None, "strih"));
}

#[test]
fn a_key_without_a_picture_says_so_unless_it_is_seen_large() {
    for (signal, note) in [("lost", "bez obrazu"), ("off", "bez obrazu"), ("late", "pred začiatkom")] {
        assert_eq!(keys(&with_signal(0, signal, json!({})))[0].note, note, "{signal}");
    }
    assert_eq!(keys(&with_signal(1, "lost", json!({})))[1].note, "v programe");
}

/// The rig is tested with it, and nobody shall take it during a service.
#[test]
fn test_has_a_key_only_while_it_is_somewhere() {
    let sources = |state: State| keys(&state).into_iter().map(|key| key.source).collect::<Vec<_>>();
    assert_eq!(sources(state(json!({}))), [Pre, Pro, Post]);
    assert_eq!(sources(state(json!({"program": "test"}))), [Pre, Pro, Post, Test]);
    assert_eq!(sources(state(json!({"preview": "test"}))), [Pre, Pro, Post, Test]);
}

fn asked(command: Command) -> Value {
    serde_json::to_value(command).unwrap()
}

fn program(source: &str, kind: &str) -> Option<Value> {
    Some(json!({"name": "program", "args": {"source": source, "kind": kind}}))
}

/// What the page shows: PRO goes out and POST comes next, but for this.
fn shown(but: Value) -> Shown {
    Shown::of(&state(but))
}

/// What a press of one of the two keys asks for.
fn changed(hand: &mut Hand, shown: Shown, kind: TransitionKind, now_ms: u64) -> Option<Value> {
    hand.change(shown, kind, now_ms).map(asked)
}

#[test]
fn a_key_changes_only_the_preview() {
    let (command, _) = Hand::default().choose(Pre, 0);
    assert_eq!(asked(command), json!({"name": "preview", "args": {"source": "pre"}}));
}

#[test]
fn what_is_in_the_preview_goes_out() {
    let mut hand = Hand::default();
    assert_eq!(changed(&mut hand, shown(json!({})), Cut, 0), program("post", "cut"));
    assert_eq!(changed(&mut hand, shown(json!({})), Fade, 0), program("post", "fade"));
}

#[test]
fn what_was_chosen_goes_out_also_before_the_page_shows_it() {
    let mut hand = Hand::default();
    let (_, first) = hand.choose(Pre, 0);
    let (_, second) = hand.choose(Test, 0);
    // It is about the choice before this one.
    hand.is_heard(first, shown(json!({})), 0);
    assert_eq!(changed(&mut hand, shown(json!({})), Cut, 9000), program("test", "cut"));
    // It was not put there, being on the air already for example. Whoever is as quick as this means it all the same.
    hand.is_heard(second, shown(json!({})), 9000);
    assert_eq!(changed(&mut hand, shown(json!({})), Fade, 9499), program("test", "fade"));
    assert_eq!(changed(&mut hand, shown(json!({})), Fade, 9500), program("post", "fade"));
}

#[test]
fn a_double_click_is_one_press() {
    let mut hand = Hand::default();
    let (before, after) = (shown(json!({})), shown(json!({"program": "post", "preview": "pro"})));
    assert_eq!(changed(&mut hand, before, Cut, 1000), program("post", "cut"));
    assert_eq!(changed(&mut hand, before, Cut, 1200), program("post", "cut"));
    hand.sees(after, 1300);
    assert_eq!(changed(&mut hand, after, Cut, 1799), None);
    assert_eq!(changed(&mut hand, after, Cut, 1800), program("pro", "cut"));
}

/// The press can come before the page has told the hand what it shows.
#[test]
fn what_just_came_is_not_what_was_meant() {
    let mut hand = Hand::default();
    hand.sees(shown(json!({})), 0);
    let other = shown(json!({"preview": "pre"}));
    assert_eq!(changed(&mut hand, other, Cut, 5000), program("post", "cut"));
    assert_eq!(changed(&mut hand, other, Cut, 5500), program("pre", "cut"));
}

#[test]
fn of_several_changes_the_one_from_half_a_second_ago_was_seen() {
    let mut hand = Hand::default();
    for (preview, now) in [("post", 0), ("pre", 1000), ("test", 1400), ("post", 1700)] {
        hand.sees(shown(json!({"preview": preview})), now);
    }
    let mut at = |now| changed(&mut hand, shown(json!({})), Cut, now);
    assert_eq!([at(1700), at(1899)], [program("pre", "cut"), program("pre", "cut")]);
    assert_eq!([at(1900), at(2199)], [program("test", "cut"), program("test", "cut")]);
    assert_eq!(at(2200), program("post", "cut"));
}

/// Somebody else may have changed it since, and the page would undo that.
#[test]
fn what_is_on_the_air_already_is_not_asked_for_again() {
    let mut hand = Hand::default();
    let now = shown(json!({}));
    hand.sees(shown(json!({"preview": "pro", "program": "post"})), 0);
    assert_eq!([Cut, Fade].map(|kind| changed(&mut hand, now, kind, 100)), [None, None]);
    // Unless it was chosen just now: the page may be behind.
    hand.choose(Pro, 100);
    assert_eq!(changed(&mut hand, now, Cut, 200), program("pro", "cut"));
}

#[test]
fn of_two_people_who_cut_to_the_same_source_the_second_one_does_not_take_it_back() {
    let mut hand = Hand::default();
    hand.sees(shown(json!({"preview": "pre"})), 0);
    let (_, turn) = hand.choose(Post, 50);
    hand.sees(shown(json!({})), 100);
    hand.is_heard(turn, shown(json!({})), 110);
    let after = shown(json!({"program": "post", "preview": "pro"}));
    hand.sees(after, 5000);
    assert_eq!(changed(&mut hand, after, Cut, 5100), None);
}

#[test]
fn a_cut_ends_the_fade_and_does_not_come_after_it() {
    let fades = |but| {
        let mut state = state(json!({"transition": {"active": true, "kind": "fade", "durationMs": 2000}}));
        state.preview = but;
        Shown::of(&state)
    };
    let mut hand = Hand::default();
    hand.sees(fades(Post), 0);
    assert_eq!(changed(&mut hand, fades(Post), Cut, 1000), program("pro", "cut"));
    // Also when the next one was chosen during the fade.
    let (_, turn) = hand.choose(Pre, 1050);
    hand.sees(fades(Pre), 1100);
    hand.is_heard(turn, fades(Pre), 1100);
    let rests = shown(json!({"preview": "pre"}));
    hand.sees(rests, 2000);
    assert_eq!(changed(&mut hand, rests, Cut, 2499), None);
    // This key did nothing before.
    assert_eq!(changed(&mut hand, rests, Fade, 2000), program("pre", "fade"));
    assert_eq!(changed(&mut hand, rests, Cut, 2500), program("pre", "cut"));

    // What is chosen after the fade is not meant for it.
    hand.sees(fades(Pre), 5000);
    hand.sees(rests, 6000);
    hand.choose(Post, 6100);
    assert_eq!(changed(&mut hand, rests, Cut, 6200), program("post", "cut"));
}

/// For hours nobody wants to change anything, and there is always something in the preview.
#[test]
fn a_stray_press_changes_nothing() {
    let press = |hand: &mut Hand, shown, kind, now| hand.press(shown, kind, now).map(|it| it.map(asked));
    let mut hand = Hand::default();
    let (before, after) = (shown(json!({})), shown(json!({"program": "post", "preview": "pro"})));
    hand.sees(before, 0);
    let choose_first = Err("Najprv vyber, čo má ísť do programu");
    assert!(!hand.is_ready(0), "the page was just opened");
    assert_eq!(
        [Cut, Fade].map(|kind| press(&mut hand, before, kind, 1000)),
        [choose_first.clone(), choose_first.clone()]
    );
    // Also when it is there already.
    let (_, turn) = hand.choose(Post, 1050);
    hand.is_heard(turn, before, 1100);
    assert!(hand.is_ready(1100));
    assert_eq!(press(&mut hand, before, Cut, 2000), Ok(program("post", "cut")));
    hand.sees(after, 2100);
    assert!(!hand.is_ready(2100));
    // The second one of a double click is no stray one.
    assert_eq!(press(&mut hand, after, Cut, 2200), Ok(None));
    assert_eq!(press(&mut hand, after, Cut, 3000), choose_first);
}

#[test]
fn somebody_else_can_choose_it() {
    let mut hand = Hand::default();
    let mut sees = |but: Value, now| {
        hand.sees(shown(but), now);
        hand.is_ready(now)
    };
    assert!(!sees(json!({}), 0));
    assert!(sees(json!({"preview": "pre"}), 1000), "it was chosen on the Stream Deck");
    assert!(sees(json!({"preview": "pre"}), 2000), "nothing has changed since");
    assert!(!sees(json!({"program": "pre", "preview": "pro"}), 3000), "and it went out from there");
}

/// Neither what was there before nor what is there now: nobody has seen it.
#[test]
fn a_press_that_was_in_vain_does_nothing_when_somebody_else_has_just_chosen() {
    let mut hand = Hand::default();
    hand.sees(shown(json!({})), 0);
    let now = shown(json!({"preview": "pre"}));
    hand.sees(now, 5000);
    assert!(hand.is_ready(5000));
    assert_eq!(hand.press(now, Cut, 5200).map(|it| it.map(asked)), Ok(None));
    assert_eq!(hand.press(now, Cut, 6000).map(|it| it.map(asked)), Ok(program("pre", "cut")));
}

#[test]
fn a_fade_can_always_be_ended() {
    let fades = shown(json!({"transition": {"active": true, "kind": "fade", "durationMs": 2000}}));
    let mut hand = Hand::default();
    hand.sees(fades, 0);
    assert!(!hand.is_ready(0));
    assert_eq!(hand.press(fades, Cut, 1000).map(|it| it.map(asked)), Ok(program("pro", "cut")));
    // Also right after somebody else has chosen what comes next.
    let next = shown(json!({
        "preview": "pre", "transition": {"active": true, "kind": "fade", "durationMs": 2000},
    }));
    hand.sees(next, 1500);
    assert_eq!(hand.press(next, Cut, 1600).map(|it| it.map(asked)), Ok(program("pro", "cut")));
}

/// PRO is on the air and somebody presses its key, or TEST is refused, or there is no connection.
#[test]
fn a_choice_of_which_nothing_came_opens_nothing() {
    let mut hand = Hand::default();
    let now = shown(json!({}));
    hand.sees(now, 0);
    for source in [Pro, Test] {
        let (_, turn) = hand.choose(source, 1000);
        assert!(hand.is_ready(1000), "the answer is not there yet");
        hand.is_heard(turn, now, 1100);
        assert!(!hand.is_ready(1100));
        assert!(hand.press(now, Cut, 5000).is_err());
    }
}

/// The line is slow: the cut is not seen yet when the next one is chosen.
#[test]
fn what_is_chosen_before_the_change_is_seen_is_for_the_next_one() {
    let mut hand = Hand::default();
    hand.sees(shown(json!({})), 0);
    let after = |preview: &str| shown(json!({"program": "post", "preview": preview}));
    let (_, turn) = hand.choose(Pre, 1000);
    hand.sees(after("pro"), 1200);
    assert!(hand.is_ready(1200));
    hand.is_heard(turn, after("pre"), 1300);
    assert_eq!(hand.press(after("pre"), Cut, 1350).map(|it| it.map(asked)), Ok(program("pre", "cut")));
}

/// POST is put into the preview at the beginning of a service, and goes out two hours later.
#[test]
fn a_choice_does_not_count_for_ever() {
    let mut hand = Hand::default();
    let now = shown(json!({}));
    let (_, turn) = hand.choose(Post, 0);
    hand.is_heard(turn, now, 100);
    let minutes = |n: u64| n * 60_000;
    assert!(hand.is_ready(minutes(5) - 1));
    assert!(!hand.is_ready(minutes(5)));
    assert!(hand.press(now, Cut, minutes(5)).is_err());
    hand.choose(Post, minutes(120));
    assert_eq!(hand.press(now, Cut, minutes(121)).map(|it| it.map(asked)), Ok(program("post", "cut")));
}

#[test]
fn beside_the_keys_stands_what_they_would_do() {
    let fades = json!({"transition": {"active": true, "kind": "fade", "durationMs": 2000}});
    assert_eq!(next(&state(json!({})), true), "Do programu pôjde POST");
    assert_eq!(next(&state(json!({})), false), "Najprv vyber, čo má ísť do programu");
    assert_eq!([true, false].map(|ready| next(&state(fades.clone()), ready)), ["Fade ide, Cut ho ukončí"; 2]);
}

#[test]
fn a_picture_that_does_not_come_is_told_where_it_would_be_seen() {
    let of = |state: &State, side| {
        let film = film(state, side);
        (film.name, film.trouble)
    };
    let state = state(json!({}));
    assert_eq!(of(&state, Side::Program), ("PRO".into(), None));
    assert_eq!(of(&state, Side::Preview), ("POST".into(), None));
    for (source, signal, in_program, in_preview) in [
        (1, "lost", Some("Obraz neprichádza, stojí posledný"), Some("Obraz zo strihu neprichádza")),
        (1, "off", Some("Obraz zo strihu neprichádza"), Some("Obraz zo strihu neprichádza")),
        (2, "lost", Some("Obraz neprichádza, stojí posledný"), Some("Bez obrazu")),
        (2, "off", Some("Bez obrazu"), Some("Bez obrazu")),
        (2, "late", Some("Obraz mešká"), Some("Obraz mešká")),
        (2, "something new", None, None),
    ] {
        let id = SourceId::ALL[source];
        let program = with_signal(source, signal, json!({"program": id, "preview": "pre"}));
        assert_eq!(of(&program, Side::Program).1, in_program, "{id:?} {signal}");
        let preview = with_signal(source, signal, json!({"program": "pre", "preview": id}));
        assert_eq!(of(&preview, Side::Preview).1, in_preview, "{id:?} {signal}");
        assert_eq!(of(&preview, Side::Program).1, None, "the other one has a picture");
    }
}

#[test]
fn only_a_fade_runs() {
    let of = |active, kind, began: Option<u64>| {
        let mut transition = json!({"active": active, "kind": kind, "durationMs": 1500});
        if let Some(began) = began {
            transition["beganMs"] = json!(began);
        }
        fade(&state(json!({"transition": transition})))
    };
    assert_eq!(of(true, "fade", Some(5)), Some(control::Fade { duration_ms: 1500, began_ms: 5 }));
    assert_eq!(of(true, "fade", None), Some(control::Fade { duration_ms: 1500, began_ms: NOW }));
    assert_eq!(of(false, "fade", Some(5)), None);
    assert_eq!(of(true, "cut", Some(5)), None);
}

#[test]
fn a_page_that_came_during_a_fade_shows_the_rest_of_it() {
    let fade = control::Fade { duration_ms: 2000, began_ms: NOW };
    for (now, gone) in [(NOW - 400, 0), (NOW, 0), (NOW + 999, 0), (NOW + 1000, 1000), (NOW + 1500, 1500)] {
        assert_eq!(fade.gone_ms(now), gone, "{now}");
    }
    assert_eq!(fade.gone_ms(NOW + 9000), 2000);
}

fn row(mood: Mood, says: &str, is_on: bool, since_ms: Option<u64>) -> Row {
    Row { mood, says: says.into(), is_on, since_ms }
}

#[test]
fn the_broadcast_says_whether_people_see_it() {
    for (on, is, says, top, mood) in [
        (false, "off", "nevysiela sa", "NEVYSIELA SA", Mood::Off),
        (false, "live", "nevysiela sa", "NEVYSIELA SA", Mood::Off),
        (true, "off", "spája sa", "SPÁJA SA", Mood::Bad),
        (true, "connecting", "spája sa", "SPÁJA SA", Mood::Bad),
        (true, "live", "ide von", "NAŽIVO", Mood::Good),
        (true, "retrying", "výpadok, spája sa znova", "VÝPADOK", Mood::Bad),
        (true, "something new", "spája sa", "SPÁJA SA", Mood::Bad),
    ] {
        let state = state(json!({"broadcast": {"on": on, "state": is, "sinceMs": 7}}));
        assert_eq!(broadcast(&state), row(mood, says, on, on.then_some(7)), "{is}");
        assert_eq!(on_air(&state), (top, mood), "{is}");
    }
}

#[test]
fn the_recording_says_what_is_written_and_when_it_ends() {
    let of = |told: Value| recording(&serde_json::from_value(told).unwrap(), NOW);
    let written = |ends: Option<u64>| {
        let mut told = json!({"on": true, "state": "writing", "file": "a.mkv", "sinceMs": 7});
        if let Some(ends) = ends {
            told["endsAtMs"] = json!(ends);
        }
        of(told)
    };
    assert_eq!(
        of(json!({"on": false, "state": "off", "sinceMs": 7})),
        row(Mood::Off, "nenahráva sa", false, None)
    );
    let begins = row(Mood::Good, "začína sa", true, Some(7));
    assert_eq!(of(json!({"on": true, "state": "starting", "sinceMs": 7})), begins);
    assert_eq!(of(json!({"on": true, "state": "off", "sinceMs": 7})), begins);
    assert_eq!(written(None), row(Mood::Good, "a.mkv", true, Some(7)));
    assert_eq!(written(Some(NOW + 29_001)).says, "skončí sa o 30 s");
    assert_eq!(written(Some(NOW - 1)).says, "skončí sa o 0 s");
    let fails = of(json!({"on": true, "state": "failed"}));
    assert_eq!(fails, row(Mood::Bad, "nedá sa zapísať, skúša sa znova", true, None));
}

#[test]
fn a_key_asks_for_the_other_state_by_name() {
    assert_eq!(turned(&row(Mood::Off, "", false, None)).on, Switch::Set(true));
    assert_eq!(turned(&row(Mood::Good, "", true, None)).on, Switch::Set(false));
}

#[test]
fn each_side_and_each_mood_has_its_name() {
    assert_eq!([Side::Preview, Side::Program].map(Side::name), ["Náhľad", "Program"]);
    assert_eq!(
        [None, Some(Side::Preview), Some(Side::Program)].map(|large| Side::Preview.grown(large)),
        [Some(Side::Preview), None, Some(Side::Preview)]
    );
    assert_eq!([Side::Preview, Side::Program].map(Side::within), ["náhľad", "program"]);
    assert_eq!([Mood::Off, Mood::Good, Mood::Bad].map(Mood::class), ["dot none", "dot", "dot bad"]);
}
