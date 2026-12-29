use serde_json::{Value, json};
use st_api::SourceId::{self, Post, Pre, Pro, Test};
use st_api::{Command, State, Switch, TransitionKind};
use st_ui::control::{
    Fade, Key, Mood, Row, Side, broadcast, fade, film, keys, on_air, pressed, recording, taken, turned,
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

#[test]
fn a_key_changes_only_the_preview() {
    assert_eq!(asked(pressed(Pre)), json!({"name": "preview", "args": {"source": "pre"}}));
}

/// By its name, so that it can be asked for twice.
#[test]
fn a_change_asks_for_what_the_page_shows() {
    let program =
        |source: &str, kind: &str| json!({"name": "program", "args": {"source": source, "kind": kind}});
    let rests = state(json!({}));
    assert_eq!(asked(taken(&rests, TransitionKind::Fade)), program("post", "fade"));
    assert_eq!(asked(taken(&rests, TransitionKind::Cut)), program("post", "cut"));
    let fades = state(json!({"transition": {"active": true, "kind": "fade", "durationMs": 2000}}));
    assert_eq!(asked(taken(&fades, TransitionKind::Cut)), program("pro", "cut"), "it ends the fade");
    assert_eq!(asked(taken(&fades, TransitionKind::Fade)), program("post", "fade"));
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
    assert_eq!(of(true, "fade", Some(5)), Some(Fade { duration_ms: 1500, began_ms: 5 }));
    assert_eq!(of(true, "fade", None), Some(Fade { duration_ms: 1500, began_ms: NOW }));
    assert_eq!(of(false, "fade", Some(5)), None);
    assert_eq!(of(true, "cut", Some(5)), None);
}

#[test]
fn a_page_that_came_during_a_fade_shows_the_rest_of_it() {
    let fade = Fade { duration_ms: 2000, began_ms: NOW };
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
