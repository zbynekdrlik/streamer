//! What dcontroller reads and writes.

mod common;

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::Router;
use common::{Client, fetch, fetch_whole, get, post, pretend};
use serde_json::{Value, json};
use st_api::{Signal, StreamerApi};
use st_core::Setup;
use st_server::Identity;
use tokio::net::TcpListener;
use wstack_state::Link;

const API: &str = include_str!("../../../docs/API.md");

const COMPUTER: &str = "stream-test";

async fn simulator(folder: Option<PathBuf>) -> SocketAddr {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: COMPUTER.into(),
        fade_ms: 200,
        people: vec!["companion".into()],
    };
    let simulator = st_sim::start(setup, folder).unwrap();
    let beside = st_sim::control(simulator.pretend);
    let address = serve(Identity::named(COMPUTER), simulator.link, beside).await;
    let mut client = Client::connect(address).await;
    client.until("the pictures", |s| s.sources.iter().all(|x| x.signal == Signal::Ok)).await;
    address
}

async fn serve(identity: Identity, link: Link<StreamerApi>, beside: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = st_server::router("1.2.3", identity, link, beside);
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

    pretend(address, "/sim/disk", json!({"works": false})).await;
    assert_eq!(post(address, "/recording", json!({"on": true})).await.0, 200);
    let status = until(address, |status| status["health"] == "bad").await;
    assert_eq!(status["problems"].as_array().unwrap().len(), 2, "{status}");
}

async fn until(address: SocketAddr, is_so: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..500 {
        let status = get(address, "/api/status").await;
        if is_so(&status) {
            return status;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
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
    let (code, body) = fetch(address, "GET", "/api/config", "", None).await;
    assert_eq!(code, 503, "{body}");
    assert!(serde_json::from_str::<Value>(&body).unwrap()["error"].is_string(), "{body}");
}

/// mediabox writes the file, and it can be there later than streamer.
#[tokio::test]
async fn the_computer_is_the_one_of_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("machine.json");
    let setup = Setup { version: "1".into(), box_name: "x".into(), fade_ms: 0, people: Vec::new() };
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
async fn the_length_of_the_fade_is_set_and_kept() {
    let folder = tempfile::tempdir().unwrap();
    let address = simulator(Some(folder.path().into())).await;
    let mut client = Client::connect(address).await;
    let (config, tag) = settings(address).await;
    assert_eq!(config, json!({"version": 1, "fadeMs": 200}));

    let example = API.split_once("```json config\n").unwrap().1.split_once("```").unwrap().0;
    let new: Value = serde_json::from_str(example).unwrap();
    assert_eq!(save(address, &tag, new.clone()).await, (200, new.clone()));
    client.until("told to the clients", |state| state.fade_ms == 2000).await;
    let (now, tag_now) = settings(address).await;
    assert_eq!(now, new);
    assert_ne!(tag_now, tag);

    let (code, body) = save(address, &tag, json!({"version": 1, "fadeMs": 700})).await;
    assert_eq!(code, 412, "it was read before the change: {body}");
    assert!(body["error"].is_string(), "{body}");
    assert_eq!(settings(address).await, (new, tag_now));
}

#[tokio::test]
async fn wrong_settings_are_refused_with_the_field() {
    let address = simulator(None).await;
    let before = settings(address).await;
    for (config, word) in [
        (json!({"version": 1, "fadeMs": 10_001}), "fadeMs"),
        (json!({"version": 1, "fadeMs": "long"}), "fadeMs"),
        (json!({"version": 1, "fadeMs": -1}), "fadeMs"),
        (json!({"version": 1}), "fadeMs"),
        (json!({"version": 2, "fadeMs": 1}), "version"),
        (json!({"version": 1, "fadeMs": 1, "people": ["dcontroller"]}), "people"),
        (json!([]), "invalid"),
    ] {
        let (code, body) = save(address, "*", config.clone()).await;
        assert_eq!(code, 400, "{config}: {body}");
        assert!(body["error"].as_str().unwrap().contains(word), "{config}: {body}");
    }
    let good = Some(json!({"version": 1, "fadeMs": 1}));
    let (code, body) = fetch(address, "PUT", "/api/config", "", good.clone()).await;
    assert_eq!((code, body.contains("If-Match")), (400, true), "{body}");
    let headers = "if-match: *\r\norigin: http://example.org\r\n";
    let (code, body) = fetch(address, "PUT", "/api/config", headers, good).await;
    assert_eq!(code, 403, "a page from elsewhere: {body}");
    assert_eq!(settings(address).await, before);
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
    let longest = schema["properties"]["fadeMs"]["maximum"].clone();
    assert_eq!(save(address, "*", json!({"version": 1, "fadeMs": longest})).await.0, 200);
    assert_eq!(get(address, "/api/sources").await, json!({"errors": []}));
}
