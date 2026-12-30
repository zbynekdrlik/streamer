//! What the server gets from the owner of the rules.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{fs, io};

use serde::de::DeserializeOwned;
use serde_json::{Value, json, to_value};
use st_api::{
    AlertCode, Ask, BroadcastSent, Changed, Command, ErrorCode, Inputs, OnAir, Outcome, Outputs,
    PicturesMade, RecordingWritten, Settings, Signal, SourceId, State, StreamerApi,
};
use st_core::{News, Now, Setup};
use st_desk::{Counts, Desk};
use tempfile::TempDir;
use tokio::sync::oneshot;
use wstack_state::{Link, Request, Watch};

const DECK: Option<&str> = Some("companion");

fn at(run_ms: u64) -> Now {
    Now { wall_ms: 1_000_000 + run_ms, run_ms }
}

/// What the engine would have counted.
struct Counted;

impl Counts for Counted {
    fn inputs(&self) -> Inputs {
        Inputs { since_ms: 1_000_007, picture: None, sound: None }
    }

    fn outputs(&self) -> Outputs {
        Outputs {
            since_ms: 1_000_008,
            pictures: PicturesMade { made: 9, ..PicturesMade::default() },
            broadcast: BroadcastSent::default(),
            recording: RecordingWritten::default(),
            ndi: None,
            dante: None,
        }
    }
}

/// What the options of the program say.
fn usual() -> Settings {
    Settings { fade_ms: 1000, pre: "http://pre/".into(), ..Settings::default() }
}

fn open(folder: Option<PathBuf>) -> io::Result<Desk> {
    open_with(usual(), folder)
}

fn open_with(settings: Settings, folder: Option<PathBuf>) -> io::Result<Desk> {
    open_at(settings, folder, at(0))
}

fn open_at(settings: Settings, folder: Option<PathBuf>, now: Now) -> io::Result<Desk> {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: "stream-test".into(),
        settings,
        people: vec!["companion".into()],
    };
    Desk::open(setup, folder, now)
}

fn folder() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state");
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
    desk.serve(Request::Command { command, client: client.map(String::from), reply }, now, &Counted);
    answer.try_recv().expect("no answer")
}

fn watch(desk: &mut Desk) -> Watch<StreamerApi> {
    let (reply, mut answer) = oneshot::channel();
    desk.serve(Request::Watch { reply }, at(0), &Counted);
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
    desk.serve(
        Request::Command { command: program("pro"), client: DECK.map(String::from), reply },
        at(10),
        &Counted,
    );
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

    fs::write(path.join("wanted.json"), "nonsense").unwrap();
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

/// What was on the air at the last service, PRO too, does not come back days later by itself.
#[tokio::test]
async fn a_start_long_after_the_end_begins_anew() {
    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    let (_folder, path) = folder();
    let wall = |wall_ms| Now { wall_ms, run_ms: 0 };
    let start = |now| open_at(usual(), Some(path.clone()), now).unwrap();
    let is_on = |desk: &Desk| {
        let state = desk.state();
        assert!(!has(state, AlertCode::Forgotten));
        (state.program, state.preview, state.broadcast.on, state.recording.on)
    };
    let service = (SourceId::Pro, SourceId::Pre, true, true);
    let mut desk = start(wall(20 * HOUR));
    assert_eq!(save(&mut desk, 1000, 400).await, Changed::Done);
    ask(&mut desk, program("pro"), DECK, wall(20 * HOUR));
    ask(&mut desk, broadcast(true), DECK, wall(20 * HOUR));
    // Nobody does anything for four hours.
    desk.step(Now { wall_ms: 20 * HOUR, run_ms: 5_000 });
    desk.step(Now { wall_ms: 24 * HOUR + MINUTE - 1, run_ms: 4 * HOUR });
    assert_eq!(is_on(&desk), service);
    drop(desk);

    assert_eq!(is_on(&start(wall(25 * HOUR))), service, "a repair in the middle of a service");
    assert_eq!(is_on(&start(wall(HOUR))), service, "somebody has put the clock back");
    let desk = start(wall(25 * HOUR + 1));
    assert_eq!(is_on(&desk), (SourceId::Pre, SourceId::Post, false, false));
    assert_eq!(desk.settings().fade_ms, 400, "those hold for good");
}

/// 0.15.1 did not say when it ran.
#[test]
fn a_file_that_does_not_say_when_is_an_old_one() {
    let (_folder, path) = folder();
    fs::create_dir_all(&path).unwrap();
    let kept = json!({"program": "pro", "preview": "test", "broadcast": {"on": true, "run": 3}});
    fs::write(path.join("wanted.json"), kept.to_string()).unwrap();
    let now = Now { wall_ms: 1_798_646_400_000, run_ms: 0 };
    let desk = open_at(usual(), Some(path), now).unwrap();
    assert_eq!((desk.state().program, desk.state().broadcast.on), (SourceId::Pre, false));
    assert!(!has(desk.state(), AlertCode::Forgotten));
}

#[tokio::test]
async fn it_says_when_nothing_gets_to_the_disk() {
    let (_folder, state) = folder();
    fs::write(&state, "a file where the folder should be").unwrap();
    let mut desk = open(Some(state.clone())).unwrap();
    until(&mut desk, "told", |state| has(state, AlertCode::NotKept));
    assert_eq!(save(&mut desk, 1000, 400).await, Changed::Done);
    for _ in 0..100 {
        desk.step(at(0));
        assert!(has(desk.state(), AlertCode::NotKept), "the settings fail too, and that takes nothing back");
        sleep(Duration::from_millis(5));
    }
    fs::remove_file(&state).unwrap();
    until(&mut desk, "told again", |state| !has(state, AlertCode::NotKept));
}

/// Saves the settings as somebody who has read them.
async fn save(desk: &mut Desk, was: u32, new: u32) -> Changed {
    let [was, new] = [was, new].map(|fade_ms| Settings { fade_ms, ..usual() });
    question(desk, Ask::Change { was, new, client: DECK.map(String::from) }).await
}

async fn question<T: DeserializeOwned + Send + 'static>(desk: &mut Desk, ask: Ask) -> T {
    let (link, mut requests) = Link::new();
    let asked = tokio::spawn(async move { link.ask(ask).await.unwrap() });
    desk.serve(requests.recv().await.unwrap(), at(10), &Counted);
    asked.await.unwrap()
}

#[tokio::test]
async fn the_settings_are_kept_and_nobody_overwrites_what_is_newer() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    let mut watch = watch(&mut desk);
    let mut known = to_value(&watch.state).unwrap();
    assert_eq!(question::<Settings>(&mut desk, Ask::Settings).await, usual());
    assert_eq!(save(&mut desk, 1000, 400).await, Changed::Done);
    assert_eq!(follow(&mut watch, &mut known), [["fadeMs", "settings"]]);
    assert_eq!(save(&mut desk, 1000, 700).await, Changed::Stale);
    assert!(
        matches!(save(&mut desk, 400, 10_001).await, Changed::Refused { code: ErrorCode::BadRequest, message } if message.contains("10001"))
    );
    let right = Settings { fade_ms: 400, ..usual() };
    assert_eq!(question::<Settings>(&mut desk, Ask::Settings).await, right);
    drop(desk);
    let desk = open(Some(path)).unwrap();
    assert_eq!((desk.settings(), desk.state().settings.as_ref()), (&right, Some(&right)));
}

/// The computer says what holds for all that nobody has changed, also when it says something else than before.
#[test]
fn only_what_somebody_changed_is_kept() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    let set = |args| command(json!({"name": "settings", "args": args}));
    let good = set(json!({"tailMs": 7000, "post": "http://post/", "fadeMs": 1000}));
    assert!(matches!(ask(&mut desk, good, DECK, at(10)), Outcome::Done(_)));
    let wrong = set(json!({"tailMs": 8000, "keepFreeGb": 0}));
    assert!(matches!(ask(&mut desk, wrong, DECK, at(20)), Outcome::Failed(_)));
    drop(desk);
    let kept: Value = serde_json::from_slice(&fs::read(path.join("settings.json")).unwrap()).unwrap();
    assert_eq!(kept, json!({"tailMs": 7000, "post": "http://post/"}));
    let new = Settings { fade_ms: 300, tail_ms: 1, sound_ms: 147, ..Settings::default() };
    let mut desk = open_with(new.clone(), Some(path.clone())).unwrap();
    assert_eq!(*desk.settings(), Settings { tail_ms: 7000, post: "http://post/".into(), ..new.clone() });
    // So it is as the computer says again.
    ask(&mut desk, set(json!({"tailMs": 1, "post": ""})), DECK, at(30));
    drop(desk);
    assert_eq!(*open(Some(path)).unwrap().settings(), usual());
}

#[test]
fn a_page_is_loaded_anew_only_when_somebody_asks_for_it() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    ask(&mut desk, command(json!({"name": "reload", "args": {"source": "pre"}})), DECK, at(10));
    assert_eq!(desk.reloads(), [1, 0]);
    drop(desk);
    assert_eq!(open(Some(path)).unwrap().reloads(), [0, 0]);
}

#[test]
fn it_does_not_start_with_options_that_cannot_be() {
    let wrong = [
        Settings { fade_ms: 10_001, ..usual() },
        Settings { sound_ms: 64, ..usual() },
        Settings { pre: "presenter".into(), ..usual() },
    ];
    for settings in wrong {
        let refused = open_with(settings, None).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{refused}");
    }
}

/// Until 0.15.0 the sound could go out 55 ms after it was heard.
#[test]
fn a_delay_that_is_too_short_by_now_does_not_take_the_other_settings_along() {
    let (_folder, path) = folder();
    let before = json!({"soundMs": 55, "post": "http://post/", "tailMs": 7000});
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("settings.json"), before.to_string()).unwrap();
    let desk = open(Some(path)).unwrap();
    let expected = Settings { sound_ms: 65, post: "http://post/".into(), tail_ms: 7000, ..usual() };
    assert_eq!(*desk.settings(), expected);
}

/// Then a newer streamer can come with another length.
#[test]
fn what_nobody_has_saved_is_not_kept() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    desk.step(at(10));
    drop(desk);
    assert!(path.join("wanted.json").exists());
    assert!(!path.join("settings.json").exists());
}

#[tokio::test]
async fn damaged_settings_are_told_until_somebody_saves_some() {
    let (_folder, path) = folder();
    let mut desk = open(Some(path.clone())).unwrap();
    ask(&mut desk, program("post"), DECK, at(10));
    desk.step(at(10));
    drop(desk);
    let file = path.join("settings.json");
    // The last one is a folder, which cannot get a second name and is moved away.
    let damages: [fn(&Path); 4] = [
        |file| fs::write(file, "nonsense").unwrap(),
        |file| fs::write(file, r#"{"fadeMs": 60000}"#).unwrap(),
        |file| fs::write(file, r#"{"tailMs": 5000, "post": "presenter"}"#).unwrap(),
        |file| fs::create_dir(file).unwrap(),
    ];
    for damage in damages {
        damage(&file);
        let text = fs::read(&file).ok();
        damaged(&path).await;
        assert_eq!(fs::read(path.join("settings.damaged")).ok(), text, "somebody may still need it");
        fs::remove_file(&file).unwrap();
    }
}

async fn damaged(path: &Path) {
    for _ in 0..3 {
        let mut desk = open(Some(path.into())).unwrap();
        desk.step(at(10));
        assert!(has(desk.state(), AlertCode::SettingsLost), "nobody has saved any");
        assert!(!has(desk.state(), AlertCode::Forgotten));
        assert_eq!((desk.state().fade_ms, desk.state().program), (1000, SourceId::Post));
    }
    let mut desk = open(Some(path.into())).unwrap();
    assert_eq!(save(&mut desk, 1000, 1000).await, Changed::Done);
    assert!(!has(desk.state(), AlertCode::SettingsLost));
    drop(desk);
    assert!(!has(open(Some(path.into())).unwrap().state(), AlertCode::SettingsLost));
}

#[tokio::test]
async fn it_says_when_only_the_settings_do_not_get_to_the_disk() {
    let (_folder, path) = folder();
    // It writes there first.
    let new = path.join("settings.new");
    fs::create_dir_all(&new).unwrap();
    let mut desk = open(Some(path)).unwrap();
    desk.step(at(0));
    assert!(!has(desk.state(), AlertCode::NotKept));
    assert_eq!(save(&mut desk, 1000, 400).await, Changed::Done);
    until(&mut desk, "told", |state| has(state, AlertCode::NotKept));
    fs::remove_dir(new).unwrap();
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

#[tokio::test]
async fn what_is_counted_is_said_by_whoever_counts() {
    let mut desk = open(None).unwrap();
    assert_eq!(question::<Inputs>(&mut desk, Ask::Inputs).await, Counted.inputs());
    assert_eq!(question::<Outputs>(&mut desk, Ask::Outputs).await, Counted.outputs());
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An address that somebody wrote over can be found again.
#[test]
fn the_log_says_what_a_setting_was_before() {
    let log = Log::default();
    let to = log.clone();
    let subscriber =
        tracing_subscriber::fmt().with_ansi(false).without_time().with_writer(move || to.clone()).finish();
    tracing::subscriber::with_default(subscriber, || {
        let mut desk = open(None).unwrap();
        let set = |args| command(json!({"name": "settings", "args": args}));
        for args in [json!({"pre": "http://new/", "tailMs": 30_000}), json!({}), json!({"fadeMs": 99_999})] {
            ask(&mut desk, set(args), DECK, at(1));
        }
        ask(&mut desk, program("post"), DECK, at(2));
    });
    let said = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let right = r#"the settings are {"pre":"http://new/"}, before {"pre":"http://pre/"} client="companion""#;
    assert!(said.contains(right), "{said}");
    assert_eq!(said.matches("the settings are").count(), 1, "{said}");
}
