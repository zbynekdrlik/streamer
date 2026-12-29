//! What the server gets from the owner of the rules.

use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{fs, io};

use serde_json::{Value, json, to_value};
use st_api::{AlertCode, Command, ErrorCode, OnAir, Outcome, Signal, SourceId, State, StreamerApi};
use st_core::{News, Now, Setup};
use st_desk::Desk;
use tempfile::TempDir;
use tokio::sync::oneshot;
use wstack_state::{Request, Watch};

const DECK: Option<&str> = Some("companion");

fn at(run_ms: u64) -> Now {
    Now { wall_ms: 1_000_000 + run_ms, run_ms }
}

fn open(file: Option<PathBuf>) -> io::Result<Desk> {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: "stream-test".into(),
        fade_ms: 1000,
        people: vec!["companion".into()],
    };
    Desk::open(setup, file, at(0))
}

fn folder() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("wanted.json");
    (folder, path)
}

fn command(command: Value) -> Command {
    serde_json::from_value(command).unwrap()
}

fn program(source: &str) -> Command {
    command(json!({"name": "program", "args": {"source": source, "kind": "cut"}}))
}

fn broadcast(on: bool) -> Command {
    command(json!({"name": "broadcast", "args": {"on": on}}))
}

fn ask(desk: &mut Desk, command: Command, client: Option<&str>, now: Now) -> Outcome {
    let (reply, mut answer) = oneshot::channel();
    desk.serve(Request::Command { command, client: client.map(String::from), reply }, now);
    answer.try_recv().expect("no answer")
}

fn watch(desk: &mut Desk) -> Watch<StreamerApi> {
    let (reply, mut answer) = oneshot::channel();
    desk.serve(Request::Watch { reply }, at(0));
    answer.try_recv().expect("no answer")
}

fn has(state: &State, code: AlertCode) -> bool {
    state.alerts.iter().any(|alert| alert.code == code)
}

/// As a client does it: each change over what it has.
fn follow(watch: &mut Watch<StreamerApi>, known: &mut Value) -> Vec<Vec<String>> {
    let mut names = Vec::new();
    while let Ok(change) = watch.changes.try_recv() {
        assert_eq!(known["rev"], change.rev - 1, "one is missing");
        names.push(change.set.keys().cloned().collect());
        known["rev"] = change.rev.into();
        known["atMs"] = change.at_ms.expect("without a time").into();
        for (name, value) in change.set {
            known[name] = value;
        }
    }
    names
}

#[test]
fn a_change_has_what_is_different_and_leads_to_the_same_state() {
    let mut desk = open(None).unwrap();
    let mut watch = watch(&mut desk);
    let mut known = to_value(&watch.state).unwrap();
    assert_eq!(known, to_value(desk.state()).unwrap());

    desk.hear(News::Signal(SourceId::Test, Signal::Ok), at(10));
    assert_eq!(follow(&mut watch, &mut known), [["sources"]]);

    let done = ask(&mut desk, program("post"), DECK, at(20));
    assert!(matches!(done, Outcome::Done(ref done) if done.ok && done.rev == desk.state().rev), "{done:?}");
    assert!(follow(&mut watch, &mut known)[0].iter().all(|name| name != "sources"));
    assert_eq!(known["program"], "post");

    ask(&mut desk, broadcast(true), DECK, at(30));
    let run = desk.wanted().broadcast.run;
    desk.hear(News::Connected { run, is_connected: true }, at(40));
    for ms in 41..2000 {
        desk.step(at(ms));
    }
    follow(&mut watch, &mut known);
    assert_eq!(desk.state().broadcast.state, OnAir::Live);
    assert_eq!(known, to_value(desk.state()).unwrap());
}

#[test]
fn what_changes_nothing_tells_nothing() {
    let mut desk = open(None).unwrap();
    desk.step(at(0));
    let mut watch = watch(&mut desk);
    for ms in 0..100 {
        desk.step(at(ms));
    }
    assert!(watch.changes.is_empty());
    assert!(watch.changes.try_recv().is_err());
}

#[test]
fn the_name_of_the_client_decides() {
    let mut desk = open(None).unwrap();
    for tool in [None, Some("dcontroller")] {
        let Outcome::Failed(failed) = ask(&mut desk, program("pro"), tool, at(10)) else {
            panic!("a tool put PRO on the air");
        };
        assert!(!failed.ok);
        assert_eq!(failed.error.code, ErrorCode::PeopleOnly);
        assert!(failed.error.message.contains("PRO"), "{}", failed.error.message);
        assert_ne!(desk.state().program, SourceId::Pro);
    }
    let Outcome::Done(done) = ask(&mut desk, program("pro"), DECK, at(20)) else {
        panic!("a person did not get PRO on the air");
    };
    // It has no picture here.
    assert_eq!(to_value(done.warning).unwrap(), "no_signal");
    assert_eq!(desk.state().program, SourceId::Pro);
}

#[test]
fn what_nobody_waits_for_is_not_done() {
    let mut desk = open(None).unwrap();
    let before = desk.state().clone();
    let (reply, answer) = oneshot::channel();
    drop(answer);
    desk.serve(Request::Command { command: program("pro"), client: DECK.map(String::from), reply }, at(10));
    assert_eq!(*desk.state(), before);
}

#[test]
fn a_new_start_goes_on_with_what_was_wanted() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    assert!(!has(desk.state(), AlertCode::Forgotten), "the first start has nothing to forget");
    ask(&mut desk, program("pro"), DECK, at(10));
    ask(&mut desk, broadcast(true), DECK, at(20));
    desk.step(at(30));
    drop(desk);

    let desk = open(Some(path.clone())).unwrap();
    assert_eq!(desk.state().program, SourceId::Pro);
    assert!(desk.state().broadcast.on);
    assert!(!has(desk.state(), AlertCode::Forgotten));
    drop(desk);

    fs::write(&path, "nonsense").unwrap();
    // It ends before anything is written, and then after it.
    drop(open(Some(path.clone())).unwrap());
    let mut desk = open(Some(path.clone())).unwrap();
    assert!(!desk.state().broadcast.on);
    assert!(has(desk.state(), AlertCode::Forgotten), "nobody would know why it is not on");
    desk.step(at(10));
    drop(desk);
    let mut desk = open(Some(path.clone())).unwrap();
    assert!(has(desk.state(), AlertCode::Forgotten), "nobody has looked yet");
    ask(&mut desk, program("post"), DECK, at(20));
    desk.step(at(20));
    drop(desk);
    let desk = open(Some(path)).unwrap();
    assert_eq!((desk.state().program, has(desk.state(), AlertCode::Forgotten)), (SourceId::Post, false));
}

#[test]
fn it_says_when_nothing_gets_to_the_disk() {
    let (folder, _) = folder();
    let state = folder.path().join("state");
    fs::write(&state, "a file where the folder should be").unwrap();
    let mut desk = open(Some(state.join("wanted.json"))).unwrap();
    until(&mut desk, "told", |state| has(state, AlertCode::NotKept));
    fs::remove_file(&state).unwrap();
    until(&mut desk, "told again", |state| !has(state, AlertCode::NotKept));
}

/// The time stands meanwhile.
fn until(desk: &mut Desk, what: &str, is_so: impl Fn(&State) -> bool) {
    let began = Instant::now();
    while !is_so(desk.state()) {
        assert!(began.elapsed() < Duration::from_secs(10), "not so after 10 s: {what}");
        desk.step(at(0));
        sleep(Duration::from_millis(5));
    }
}
