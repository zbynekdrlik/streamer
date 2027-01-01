//! What clients rely on: the words of `docs/API.md`, and that an older one lives with a newer streamer.

use serde_json::{Value, json};
use st_api::{
    AlertCode, Command, Computer, ErrorCode, Inputs, Levels, OnAir, Outputs, ProgramId, Runs, Signal,
    SourceId, State, Switch, TransitionKind, Warning, Way, Writing,
};
use wstack_state::{ClientMessage, Code, ServerMessage};

const API: &str = include_str!("../../../../docs/API.md");

/// The example with this name.
fn example(name: &str) -> Value {
    let begin = format!("```json {name}\n");
    let (_, rest) = API.split_once(&begin).expect("the example is there");
    let (text, _) = rest.split_once("```").expect("the example ends");
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_state_is_as_the_document_shows_it() {
    let shown = example("state");
    let state: State = serde_json::from_value(shown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&state).unwrap(), shown);
    assert_eq!(state.api, st_api::API_VERSION);
}

#[test]
fn the_commands_are_as_the_document_shows_them() {
    for shown in example("commands").as_array().unwrap() {
        let command: Command = serde_json::from_value(shown.clone()).unwrap();
        assert_eq!(serde_json::to_value(&command).unwrap(), *shown);
    }
}

#[test]
fn the_messages_are_as_the_document_shows_them() {
    for shown in example("client").as_array().unwrap() {
        let message: ClientMessage<Command> = serde_json::from_value(shown.clone()).unwrap();
        assert_eq!(serde_json::to_value(&message).unwrap(), *shown);
    }
    for shown in example("server").as_array().unwrap() {
        let message: ServerMessage<State, ErrorCode, Warning> =
            serde_json::from_value(shown.clone()).unwrap();
        assert_ne!(message, ServerMessage::Unknown, "{shown}");
        assert_eq!(serde_json::to_value(&message).unwrap(), *shown);
    }
}

#[test]
fn the_inputs_are_as_the_document_shows_them() {
    let shown = example("inputs");
    let inputs: Inputs = serde_json::from_value(shown.clone()).unwrap();
    assert_eq!(inputs.picture.as_ref().unwrap().resends.unwrap().resend_hold_ms, 800);
    assert_eq!(serde_json::to_value(&inputs).unwrap(), shown);
    // What nobody knows is left out.
    let nothing = json!({"sinceMs": 7});
    let inputs: Inputs = serde_json::from_value(nothing.clone()).unwrap();
    assert_eq!(serde_json::to_value(&inputs).unwrap(), nothing);
    let mut unknown = shown;
    let picture = unknown["picture"].as_object_mut().unwrap();
    for known in [
        "damaged",
        "lost",
        "latencyMs",
        "quality",
        "resendHoldMs",
        "asked",
        "askedSlices",
        "recovered",
        "tooLate",
    ] {
        assert!(picture.remove(known).is_some(), "{known}");
    }
    let inputs: Inputs = serde_json::from_value(unknown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&inputs).unwrap(), unknown);
}

#[test]
fn the_outputs_are_as_the_document_shows_them() {
    let shown = example("outputs");
    let outputs: Outputs = serde_json::from_value(shown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&outputs).unwrap(), shown);
    // What nobody knows is left out.
    let mut unknown = shown;
    for (of, what) in [
        ("pictures", "leftOutAtMs"),
        ("pictures", "takesMs"),
        ("recording", "bytes"),
        ("recording", "freeBytes"),
        ("back", "from"),
        ("back", "faultAtMs"),
    ] {
        assert!(unknown[of].as_object_mut().unwrap().remove(what).is_some(), "{what}");
    }
    let outputs: Outputs = serde_json::from_value(unknown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&outputs).unwrap(), unknown);
    for whole in ["encoding", "ndi", "back"] {
        assert!(unknown.as_object_mut().unwrap().remove(whole).is_some(), "{whole}");
    }
    let outputs: Outputs = serde_json::from_value(unknown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&outputs).unwrap(), unknown);
}

#[test]
fn the_computer_is_as_the_document_shows_it() {
    let shown = example("computer");
    let computer: Computer = serde_json::from_value(shown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&computer).unwrap(), shown);
    let states: Vec<_> = computer.programs.iter().map(|program| program.state).collect();
    assert_eq!(states, [Runs::Runs, Runs::Starts, Runs::Fails, Runs::Off]);
    for id in ProgramId::ALL {
        let word = serde_json::to_value(id).unwrap();
        assert!(API.contains(&format!("`{}`", word.as_str().unwrap())), "{word}");
    }
    let nothing = json!({"processor": {}, "card": {}, "programs": []});
    assert_eq!(serde_json::to_value(Computer::default()).unwrap(), nothing);
}

#[test]
fn the_levels_are_as_the_document_shows_them() {
    let shown = example("levels");
    let levels: Levels = serde_json::from_value(shown.clone()).unwrap();
    assert_eq!(levels.preview.unwrap().lufs, None, "silence");
    assert_eq!(serde_json::to_value(levels).unwrap(), shown);
    // While the engine is away.
    assert_eq!(serde_json::from_str::<Levels>("{}").unwrap(), Levels::default());
    assert_eq!(serde_json::to_value(Levels::default()).unwrap(), json!({}));
}

#[test]
fn every_refusal_is_in_the_document() {
    let codes = [
        ErrorCode::BadRequest,
        ErrorCode::UnknownSource,
        ErrorCode::PeopleOnly,
        ErrorCode::InService,
        ErrorCode::TransitionActive,
        ErrorCode::ForeignPage,
        ErrorCode::NotFound,
        ErrorCode::NotSupported,
        ErrorCode::Unavailable,
    ];
    for code in codes {
        let word = serde_json::to_value(code).unwrap();
        let row = format!("| `{}` | {} |", word.as_str().unwrap(), code.status());
        assert!(API.contains(&row), "{row}");
    }
}

#[test]
fn a_word_of_a_newer_streamer_is_read_as_unknown() {
    fn read<T: serde::de::DeserializeOwned>() -> T {
        serde_json::from_value(json!("something-new")).unwrap()
    }
    assert_eq!(read::<SourceId>(), SourceId::Unknown);
    assert_eq!(read::<Signal>(), Signal::Unknown);
    assert_eq!(read::<TransitionKind>(), TransitionKind::Unknown);
    assert_eq!(read::<Way>(), Way::Unknown);
    assert_eq!(read::<ProgramId>(), ProgramId::Unknown);
    assert_eq!(read::<Runs>(), Runs::Unknown);
    assert_eq!(read::<OnAir>(), OnAir::Unknown);
    assert_eq!(read::<Writing>(), Writing::Unknown);
    assert_eq!(read::<AlertCode>(), AlertCode::Unknown);
    assert_eq!(read::<ErrorCode>(), ErrorCode::Unknown);
    assert_eq!(read::<Warning>(), Warning::Unknown);
}

#[test]
fn a_new_field_is_passed_over() {
    let mut shown = example("state");
    shown["later"] = json!(1);
    shown["broadcast"]["later"] = json!({});
    assert!(serde_json::from_value::<State>(shown).is_ok());
}

#[test]
fn a_switch_is_a_value_or_the_word() {
    let read = |value| serde_json::from_value::<Switch>(value);
    for now in [true, false] {
        assert!(read(json!(true)).unwrap().resolve(now));
        assert!(!read(json!(false)).unwrap().resolve(now));
        assert_eq!(read(json!("toggle")).unwrap().resolve(now), !now);
    }
    assert!(read(json!("maybe")).is_err());
}

#[test]
fn the_names_are_those_that_people_know() {
    let names = SourceId::ALL.map(SourceId::name);
    assert_eq!(names, ["PRE", "PRO", "POST", "TEST"]);
    assert_eq!(SourceId::Unknown.name(), "?");
}
