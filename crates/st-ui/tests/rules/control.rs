use serde_json::{Value, json};
use st_api::SourceId::{self, Post, Pre, Pro, Test};
use st_api::TransitionKind::{Cut, Fade};
use st_api::{Command, State, Switch, TransitionKind};
use st_ui::control::{
    self, Hand, Key, Mood, Row, Side, broadcast, fade, film, keys, on_air, recording, turned,
};

const NOW: u64 = 1_798_000_000_000;

/// PRO goes out, POST is in the preview, and everything has a picture, but for what `other` says.
fn state(other: Value) -> State {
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

fn with_signal(source: usize, signal: &str, other: Value) -> State {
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

fn program(source: &str, kind: &str) -> Value {
    json!({"name": "program", "args": {"source": source, "kind": kind}})
}

/// What a press of one of the two keys asks for.
fn changed(hand: &mut Hand, state: &State, kind: TransitionKind, now_ms: u64) -> Option<Value> {
    hand.change(state, kind, now_ms).map(asked)
}

#[test]
fn a_key_changes_only_the_preview() {
    let (command, _) = Hand::default().choose(Pre);
    assert_eq!(asked(command), json!({"name": "preview", "args": {"source": "pre"}}));
}

#[test]
fn what_was_chosen_goes_out_also_before_the_page_shows_it() {
    let (mut hand, state) = (Hand::default(), state(json!({})));
    let (_, first) = hand.choose(Pre);
    let (_, second) = hand.choose(Test);
    // It is about the choice before this one.
    hand.is_heard(first);
    assert_eq!(changed(&mut hand, &state, Cut, 0), Some(program("test", "cut")));
    // From here on the state is right.
    hand.is_heard(second);
    assert_eq!(changed(&mut hand, &state, Fade, 5000), Some(program("post", "fade")));
}

#[test]
fn a_double_click_is_one_press() {
    let state = state(json!({}));
    let mut hand = Hand::default();
    assert_eq!(changed(&mut hand, &state, Cut, 1000), Some(program("post", "cut")));
    assert_eq!(changed(&mut hand, &state, Cut, 1499), None);
    assert!(changed(&mut hand, &state, Fade, 1499).is_some(), "it is another key");
    assert_eq!(changed(&mut hand, &state, Fade, 1998), None);
    assert!(changed(&mut hand, &state, Fade, 1999).is_some());
    // Whoever chose something meanwhile means it, once.
    hand.choose(Pre);
    assert_eq!(changed(&mut hand, &state, Fade, 2000), Some(program("pre", "fade")));
    assert_eq!(changed(&mut hand, &state, Fade, 2001), None);
}

#[test]
fn a_cut_ends_the_fade_and_does_not_come_after_it() {
    let fades = state(json!({"transition": {"active": true, "kind": "fade", "durationMs": 2000}}));
    let mut hand = Hand::default();
    assert_eq!(changed(&mut hand, &fades, Fade, 0), Some(program("post", "fade")));
    for now in [1, 2] {
        assert_eq!(
            changed(&mut hand, &fades, Cut, now),
            Some(program("pro", "cut")),
            "it does no harm twice"
        );
    }
    let rests = state(json!({}));
    hand.choose(Pre);
    assert_eq!(changed(&mut hand, &fades, Cut, 1000), Some(program("pro", "cut")));
    assert_eq!(changed(&mut hand, &rests, Cut, 1200), None, "it is the same press");
    hand.sees_change(2000);
    assert_eq!([Cut, Fade].map(|kind| changed(&mut hand, &rests, kind, 2499)), [None, None]);
    assert_eq!(changed(&mut hand, &rests, Cut, 2500), Some(program("pre", "cut")));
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
    assert_eq!([Mood::Off, Mood::Good, Mood::Bad].map(Mood::class), ["dot none", "dot", "dot bad"]);
}
