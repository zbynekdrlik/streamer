//! What dcontroller reads and writes.

mod common;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use axum::Router;
use common::{Client, fetch, fetch_whole, get, post, pretend};
use serde_json::{Value, json};
use st_api::{
    Ask, Changed, Computer, ErrorCode, OnAir, Program, ProgramId, Runs, Settings, Signal, StreamerApi,
};
use st_beside::back::backs;
use st_beside::sound::sounds;
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use wstack_state::{Link, Request};

const API: &str = include_str!("../../../docs/API.md");

const COMPUTER: &str = "stream-test";

async fn simulator(folder: Option<PathBuf>) -> SocketAddr {
    simulator_of(&["companion"], folder).await
}

async fn simulator_of(people: &[&str], folder: Option<PathBuf>) -> SocketAddr {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: COMPUTER.into(),
        settings: Settings {
            fade_ms: 200,
            pre: "http://a/pre".into(),
            post: "http://a/post".into(),
            ..Settings::default()
        },
        people: people.iter().map(|&name| name.into()).collect(),
    };
    let simulator = st_sim::start(setup, folder).unwrap();
    let beside = st_sim::control(simulator.pretend, simulator.pages);
    let address = serve_on(simulator.computer, Identity::named(COMPUTER), simulator.link, beside).await;
    let mut client = Client::connect(address).await;
    client.until("the pictures", |s| s.sources.iter().all(|x| x.signal == Signal::Ok)).await;
    address
}

async fn serve(identity: Identity, link: Link<StreamerApi>, beside: Router) -> SocketAddr {
    let engine = Program { id: ProgramId::Engine, state: Runs::Runs, since_ms: None, restarts: 0 };
    let computer = Computer { programs: vec![engine], ..Computer::default() };
    serve_on(watch::channel(computer).1, identity, link, beside).await
}

async fn serve_on(
    computer: watch::Receiver<Computer>,
    identity: Identity,
    link: Link<StreamerApi>,
    beside: Router,
) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let engine = Engine {
        link,
        ears: Ears::here(sounds()),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::here(&backs()),
        pulse: Pulse::pretended(computer),
    };
    let router = st_server::router("1.2.3", identity, engine, beside);
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    address
}

/// Gives the settings and their tag.
async fn settings(address: SocketAddr) -> (Value, String) {
    let (head, body) = fetch_whole(address, "GET", "/api/config", "", None).await;
    let tag = head.lines().find_map(|line| line.strip_prefix("etag: ")).expect(&head);
    assert!(head.contains("content-type: application/json"), "{head}");
    (serde_json::from_str(&body).expect(&body), tag.into())
}

/// All of them, with a fade of this length.
fn config(fade_ms: impl Into<Value>) -> Value {
    json!({
        "version": 2, "fadeMs": fade_ms.into(), "pre": "http://a/pre", "post": "http://a/post", "tailMs": 30_000, "keepFreeGb": 5, "soundMs": 65,
    })
}

/// They with another field.
fn other(field: &str, value: impl Into<Value>) -> Value {
    let mut config = config(200);
    config[field] = value.into();
    config
}

async fn save(address: SocketAddr, tag: &str, config: Value) -> (u16, Value) {
    let tag = format!("if-match: {tag}\r\n");
    let (status, body) = fetch(address, "PUT", "/api/config", &tag, Some(config)).await;
    (status, serde_json::from_str(&body).expect(&body))
}

#[tokio::test]
async fn the_status_says_how_it_is() {
    let address = simulator(None).await;
    let mut status = get(address, "/api/status").await;
    let run = status["run_id"].take();
    assert!(run.as_str().is_some_and(|run| !run.is_empty()), "{run}");
    let machine = json!({"name": COMPUTER, "addresses": []});
    let good = json!({
        "app": "streamer", "version": "1.2.3", "run_id": null, "health": "ok", "problems": [],
        "contract": 2, "machine": machine, "state": "on", "switchable": false,
    });
    assert_eq!(status, good);

    // POST is in the preview.
    assert_eq!(pretend(address, "/sim/sources/post/signal", json!({"signal": "lost"})).await, 204);
    let status = until(address, |status| status["health"] != "ok").await;
    assert_eq!(status["health"], "warn");
    assert!(status["problems"][0].as_str().unwrap().contains("POST"), "{status}");

    pretend(address, "/sim/restreamer", json!({"works": true})).await;
    post(address, "/broadcast", json!({"on": true})).await;
    let mut client = Client::connect(address).await;
    client.until("live", |s| s.broadcast.state == OnAir::Live).await;
    assert_eq!(get(address, "/api/status").await["health"], "warn");
    pretend(address, "/sim/restreamer", json!({"works": false})).await;
    let status = until(address, |status| status["health"] == "bad").await;
    assert_eq!(status["problems"].as_array().unwrap().len(), 2, "the viewers have nothing: {status}");
    post(address, "/broadcast", json!({"on": false})).await;
    until(address, |status| status["health"] == "warn").await;

    pretend(address, "/sim/disk", json!({"works": false})).await;
    assert_eq!(post(address, "/recording", json!({"on": true})).await.0, 200);
    let status = until(address, |status| status["health"] == "bad").await;
    assert_eq!(status["problems"].as_array().unwrap().len(), 2, "{status}");
}

/// The engine hears nothing of it.
#[tokio::test]
async fn the_status_says_what_is_wrong_beside_the_engine() {
    let address = simulator(None).await;
    let ndi = json!({"name": "x", "signal": "lost", "receivers": 0, "error": "no nstack"});
    let with = |ndi: Value| json!({"ndi": ndi});
    let told = |status: &Value| (status["health"].clone(), status["problems"].clone());
    for (ndi, problem) in [(ndi, "NDI nejde: no nstack"), (Value::Null, "NDI neodpovedá")] {
        assert_eq!(pretend(address, "/sim/outputs", with(ndi)).await, 204);
        let status = until(address, |status| status["problems"][0] == problem).await;
        assert_eq!(told(&status), (json!("warn"), json!([problem])));
    }
    let programs = json!([
        {"id": "engine", "state": "runs", "restarts": 7},
        {"id": "out", "state": "fails", "restarts": 3},
        {"id": "ndi", "state": "off", "restarts": 0},
        {"id": "pages", "state": "starts", "restarts": 0},
        {"id": "view", "state": "off", "restarts": 0},
    ]);
    let computer = |programs: Value| json!({"processor": {}, "card": {}, "programs": programs});
    assert_eq!(pretend(address, "/sim/computer", computer(programs)).await, 204);
    let status = until(address, |status| status["problems"][0] != "NDI neodpovedá").await;
    let all = [
        "Program pre záznam (streamer-out.service) padá a spúšťa sa znova",
        "Program pre NDI (streamer-ndi.service) nebeží",
        "Program pre živý obraz na stránke (streamer-view.service) nebeží",
    ];
    assert_eq!(told(&status), (json!("warn"), json!(all)), "why NDI does not go is said once");
}

async fn until(address: SocketAddr, is_so: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..500 {
        let status = get(address, "/api/status").await;
        if is_so(&status) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not so: {}", get(address, "/api/status").await);
}

#[tokio::test]
async fn a_streamer_that_does_not_answer_is_bad() {
    let (link, requests) = Link::new();
    drop(requests);
    let address = serve(Identity::named(COMPUTER), link, Router::new()).await;
    let status = get(address, "/api/status").await;
    assert_eq!((&status["health"], &status["machine"]["name"]), (&json!("bad"), &json!(COMPUTER)));
    assert!(status["problems"][0].as_str().unwrap().starts_with("Streamer neodpovedá"), "{status}");
    let (code, body) = fetch(address, "GET", "/api/v1/inputs", "", None).await;
    let error: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (code, &error["error"]["code"]),
        (503, &json!("unavailable")),
        "old counts would look like new ones"
    );
    let (code, body) = fetch(address, "GET", "/api/config", "", None).await;
    assert_eq!(code, 503, "{body}");
    let (link, _) = Link::new();
    let address = serve(Identity::In("/nowhere/machine.json".into()), link, Router::new()).await;
    let status = get(address, "/api/status").await;
    let count = status["problems"].as_array().unwrap().len();
    assert_eq!((&status["health"], count), (&json!("bad"), 2), "the smaller trouble hides the bigger one");
    assert!(serde_json::from_str::<Value>(&body).unwrap()["error"].is_string(), "{body}");
}

/// Somebody saves between the look at the tag and the change. The owner of the state says so.
#[tokio::test]
async fn whoever_was_too_late_hears_it() {
    let refused = |code, message: &str| Changed::Refused { code, message: message.into() };
    for (changed, status, words) in [
        (Changed::Done, 200, "fadeMs"),
        (Changed::Stale, 412, "changed"),
        (refused(ErrorCode::BadRequest, "so not"), 400, "so not"),
        (refused(ErrorCode::PeopleOnly, "a tool"), 403, "a tool"),
    ] {
        let (link, mut requests) = Link::new();
        tokio::spawn(async move {
            while let Some(Request::Ask { ask, reply }) = requests.recv().await {
                match ask {
                    Ask::Settings => reply.send(&Settings { fade_ms: 200, ..Settings::default() }),
                    Ask::Change { client, .. } => {
                        assert_eq!(client.as_deref(), Some("dcontroller"));
                        reply.send(&changed);
                    }
                    Ask::Inputs | Ask::Outputs | Ask::IsPerson { .. } => {
                        unreachable!("the settings do not need them")
                    }
                }
            }
        });
        let address = serve(Identity::named(COMPUTER), link, Router::new()).await;
        let body = Some(config(700));
        let headers = "if-match: *\r\nx-client: dcontroller\r\n";
        let (code, body) = fetch(address, "PUT", "/api/config", headers, body).await;
        assert_eq!(code, status, "{body}");
        assert!(body.contains(words), "{body}");
    }
}

#[tokio::test]
async fn a_tool_does_not_change_the_fade_during_a_service() {
    let address = simulator(None).await;
    post(address, "/program", json!({"source": "pro", "kind": "cut"})).await;
    let new = config(700);
    let (code, body) = save(address, "*", new.clone()).await;
    assert_eq!(code, 403, "{body}");
    assert!(body["error"].as_str().unwrap().contains("tool"), "{body}");
    let headers = "if-match: *\r\nx-client: companion\r\n";
    assert_eq!(fetch(address, "PUT", "/api/config", headers, Some(new)).await.0, 200);
}

#[tokio::test]
async fn settings_that_do_not_come_or_do_not_end_are_refused() {
    let address = simulator(None).await;
    // There is room for more settings than there are now.
    let (_, body) = save(address, "*", json!("x".repeat(60_000))).await;
    assert!(body["error"].as_str().unwrap().contains("invalid type"), "it was not read: {body}");
    let (code, body) = save(address, "*", json!("x".repeat(100_000))).await;
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("did not come"), "{body}");

    let mut connection = TcpStream::connect(address).await.unwrap();
    let head = "PUT /api/config HTTP/1.1\r\nhost: sim\r\nif-match: *\r\ncontent-length: 30\r\n\r\n{";
    connection.write_all(head.as_bytes()).await.unwrap();
    let mut answer = [0; 12];
    let read = timeout(Duration::from_secs(10), connection.read_exact(&mut answer));
    read.await.expect("it waits for ever").unwrap();
    assert_eq!(&answer, b"HTTP/1.1 400");
}

/// mediabox writes the file, and it can be there later than streamer.
#[tokio::test]
async fn the_computer_is_the_one_of_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("machine.json");
    let setup = Setup {
        version: "1".into(),
        box_name: "x".into(),
        settings: Settings {
            fade_ms: 200,
            pre: "http://a/pre".into(),
            post: "http://a/post".into(),
            ..Settings::default()
        },
        people: Vec::new(),
    };
    let simulator = st_sim::start(setup, None).unwrap();
    let address = serve(Identity::In(file.clone()), simulator.link, Router::new()).await;
    let status = until(address, |status| status["problems"].as_array().unwrap().len() == 1).await;
    assert_eq!((&status["health"], status.get("machine")), (&json!("warn"), None));
    assert!(status["problems"][0].as_str().unwrap().contains("machine.json"), "{status}");

    let text = r#"{"name": "stream-snv", "venue": "snv", "addresses": ["10.77.9.204", "127.0.0.1"]}"#;
    std::fs::write(&file, text).unwrap();
    let status = get(address, "/api/status").await;
    assert_eq!(status["machine"], json!({"name": "stream-snv", "addresses": ["10.77.9.204"]}));
    assert_eq!((&status["health"], &status["problems"]), (&json!("ok"), &json!([])));
}

#[tokio::test]
async fn the_settings_are_set_and_kept() {
    let folder = tempfile::tempdir().unwrap();
    let address = simulator(Some(folder.path().into())).await;
    let mut client = Client::connect(address).await;
    let (before, tag) = settings(address).await;
    assert_eq!(before, config(200));

    let example = API.split_once("```json config\n").unwrap().1.split_once("```").unwrap().0;
    let new: Value = serde_json::from_str(example).unwrap();
    assert_eq!(save(address, &tag, new.clone()).await, (200, new.clone()));
    let told = |state: &st_api::State| state.settings.as_ref().is_some_and(|it| it.sound_ms == 147);
    let state = client.until("told to the clients", told).await;
    let mut all = serde_json::to_value(&state.settings).unwrap();
    all["version"] = 2.into();
    assert_eq!(all, new);
    let (now, tag_now) = settings(address).await;
    assert_eq!(now, new);
    assert_ne!(tag_now, tag);

    let (code, body) = save(address, &tag, config(700)).await;
    assert_eq!(code, 412, "it was read before the change: {body}");
    assert!(body["error"].is_string(), "{body}");
    assert_eq!(settings(address).await, (new, tag_now));
}

#[tokio::test]
async fn wrong_settings_are_refused_with_the_field() {
    let address = simulator(None).await;
    let before = settings(address).await;
    let mut short = config(200);
    short.as_object_mut().unwrap().remove("soundMs");
    for (config, word) in [
        (config(10_001), "fadeMs"),
        (config("long"), "fadeMs"),
        (config(-1), "fadeMs"),
        (other("tailMs", 600_001), "tailMs"),
        (other("keepFreeGb", 0), "keepFreeGb"),
        (other("soundMs", 64), "soundMs"),
        (other("pre", "presenter"), "pre"),
        (other("post", "ftp://a/"), "post"),
        (short, "soundMs"),
        // One that a scene kept before there were more of them.
        (json!({"version": 1, "fadeMs": 1}), "version"),
        (other("people", json!(["dcontroller"])), "people"),
        (json!([]), "invalid"),
    ] {
        let (code, body) = save(address, "*", config.clone()).await;
        assert_eq!(code, 400, "{config}: {body}");
        assert!(body["error"].as_str().unwrap().contains(word), "{config}: {body}");
    }
    let good = Some(config(1));
    let (code, body) = fetch(address, "PUT", "/api/config", "", good.clone()).await;
    assert_eq!((code, body.contains("If-Match")), (400, true), "{body}");
    let headers = "if-match: *\r\norigin: http://example.org\r\n";
    let (code, body) = fetch(address, "PUT", "/api/config", headers, good).await;
    assert_eq!(code, 403, "a page from elsewhere: {body}");
    assert_eq!(settings(address).await, before);
}

/// dcontroller has a button for a late sound only where the schema says that it is taken during a broadcast.
#[tokio::test]
async fn the_schema_says_whether_a_late_sound_may_be_put_right_live() {
    let live = |schema: &Value| schema["properties"]["soundMs"].get("x-live").cloned();
    let address = simulator(None).await;
    assert_eq!(live(&get(address, "/api/schema").await), None, "nobody named dcontroller's page here");

    for (tool, page) in [("dcontroller", "dcontroller-page"), ("mcontrol", "mcontrol-page")] {
        let address = simulator_of(&["companion", page], None).await;
        post(address, "/program", json!({"source": "pro", "kind": "cut"})).await;
        post(address, "/broadcast", json!({"on": true})).await;
        let schema = get(address, "/api/schema").await;
        assert_eq!(live(&schema), Some(json!(true)), "{page}");
        assert_eq!(schema.to_string().matches("x-live").count(), 1, "it is the sound only");
        for (client, status) in [(tool, 403), (page, 200)] {
            let headers = format!("if-match: *\r\nx-client: {client}\r\n");
            let new = Some(other("soundMs", 90));
            assert_eq!(fetch(address, "PUT", "/api/config", &headers, new).await.0, status, "{client}");
        }
        assert_eq!(get(address, "/api/v1/state").await["broadcast"]["on"], true);
    }

    // The form is made from it also when the engine does not answer. Nothing is taken then.
    let (link, _) = Link::new();
    let address = serve(Identity::named(COMPUTER), link, Router::new()).await;
    assert_eq!(live(&get(address, "/api/schema").await), None);
}

/// dcontroller makes its form from it.
#[tokio::test]
async fn the_schema_has_every_setting() {
    let address = simulator(None).await;
    let schema = get(address, "/api/schema").await;
    let (config, _) = settings(address).await;
    let names = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&schema["properties"]), names(&config));
    assert_eq!(schema["properties"]["version"]["const"], config["version"]);
    assert_eq!(schema["properties"]["version"]["readOnly"], true);
    assert_eq!(schema["required"].as_array().unwrap().len(), config.as_object().unwrap().len());
    // What it allows is taken, and nothing beyond it.
    for field in ["fadeMs", "tailMs", "keepFreeGb", "soundMs"] {
        let edge = |name: &str| schema["properties"][field][name].as_i64().unwrap();
        let (least, most) = (edge("minimum"), edge("maximum"));
        for (value, status) in [(least, 200), (most, 200), (least - 1, 400), (most + 1, 400)] {
            assert_eq!(save(address, "*", other(field, value)).await.0, status, "{field}: {value}");
        }
    }
    for field in ["pre", "post"] {
        let longest = schema["properties"][field]["maxLength"].as_u64().unwrap() as usize;
        for (length, status) in [(longest, 200), (longest + 1, 400)] {
            let address_of = format!("http://{}", "a".repeat(length - 7));
            assert_eq!(save(address, "*", other(field, address_of)).await.0, status, "{field}: {length}");
        }
    }
    assert_eq!(get(address, "/api/sources").await, json!({"errors": []}));
}
