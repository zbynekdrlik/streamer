//! The API as its clients see it, over the network.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use common::{Client, fetch, get, post, pretend};
use serde_json::{Value, json};
use st_api::{AlertCode, OnAir, Signal, SourceId, Writing};
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity};
use tokio::net::TcpListener;

async fn simulator() -> SocketAddr {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: "stream-test".into(),
        fade_ms: 200,
        people: vec!["companion".into()],
    };
    let simulator = st_sim::start(setup, None).unwrap();
    let engine = Engine { link: simulator.link, ears: Ears::here(simulator.sounds), eyes: Eyes::shut() };
    let beside = st_sim::control(simulator.pretend);
    let router = st_server::router("1.2.3", Identity::named("stream-test"), engine, beside);
    listen(router).await
}

async fn listen(router: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    address
}

#[tokio::test]
async fn a_service_from_the_beginning_to_the_end() {
    let address = simulator().await;
    let mut deck = Client::connect(address).await;
    deck.hello("companion").await;
    let mut page = Client::connect(address).await;
    let state = deck.until("the pictures", |s| s.sources.iter().all(|x| x.signal == Signal::Ok)).await;
    assert_eq!((state.box_name.as_str(), state.version.as_str(), state.api), ("stream-test", "1.2.3", 1));

    assert_eq!(deck.run("program", json!({"source": "pre", "kind": "cut"})).await["ok"], true);
    // Whoever gives the command sees the change before the answer.
    assert_eq!(deck.state().program, SourceId::Pre);
    deck.run("broadcast", json!({"on": true})).await;
    let state = page.until("on the air", |s| s.broadcast.state == OnAir::Live).await;
    assert_eq!(state.broadcast.by.as_deref(), Some("companion"));

    deck.run("preview", json!({"source": "pro"})).await;
    deck.run("take", json!({"kind": "fade"})).await;
    assert!(deck.state().transition.active);
    page.until("the end of the fade", |s| s.program == SourceId::Pro && !s.transition.active).await;
    let state = page.until("recorded", |s| s.recording.state == Writing::Writing).await;
    assert!(state.recording.file.as_ref().is_some_and(|name| name.ends_with(".mkv")), "{state:?}");

    deck.run("program", json!({"source": "post", "kind": "cut"})).await;
    deck.run("broadcast", json!({"on": false})).await;
    let state = page.until("the end", |s| s.broadcast.state == OnAir::Off).await;
    assert!(state.recording.ends_at_ms.is_some(), "it ends by itself: {state:?}");
    deck.run("recording", json!({"on": false})).await;
    page.until("nothing is recorded", |s| s.recording.state == Writing::Off).await;
}

#[tokio::test]
async fn pro_is_for_people() {
    let address = simulator().await;
    let mut tool = Client::connect(address).await;
    let pro = json!({"source": "pro", "kind": "cut"});
    let answer = tool.run("program", pro.clone()).await;
    assert_eq!(answer["error"]["code"], "people_only", "without a name: {answer}");
    tool.hello("rig-test").await;
    assert_eq!(tool.run("program", pro.clone()).await["error"]["code"], "people_only");
    assert_eq!(tool.run("preview", json!({"source": "pro"})).await["error"]["code"], "people_only");

    for headers in ["", "x-client: rig-test\r\n"] {
        let (status, text) = fetch(address, "POST", "/api/v1/program", headers, Some(pro.clone())).await;
        assert_eq!(status, 403, "{text}");
        assert!(text.contains("people_only"), "{text}");
    }
    let state = get(address, "/api/v1/state").await;
    assert_ne!(state["program"], "pro");
    assert_ne!(state["preview"], "pro");
}

#[tokio::test]
async fn every_command_works_over_http() {
    let address = simulator().await;
    Client::connect(address).await.until("a picture", |s| s.sources[0].signal == Signal::Ok).await;
    let state = async || get(address, "/api/v1/state").await;
    let done = async |path: &str, args: Value| {
        let (status, answer) = post(address, path, args).await;
        assert_eq!((status, &answer["ok"]), (200, &true.into()), "{path}: {answer}");
        assert_eq!(answer["rev"].as_u64().map(|rev| rev > 1), Some(true), "{answer}");
    };
    done("/program", json!({"source": "test", "kind": "cut"})).await;
    done("/preview", json!({"source": "post"})).await;
    assert_eq!((&state().await["program"], &state().await["preview"]), (&"test".into(), &"post".into()));
    done("/take", json!({"kind": "cut"})).await;
    assert_eq!(state().await["program"], "post");
    done("/broadcast", json!({"on": true})).await;
    done("/recording", json!({"on": "toggle"})).await;
    let state = state().await;
    assert_eq!((&state["broadcast"]["on"], &state["recording"]["on"]), (&true.into(), &true.into()));
    assert_eq!(state["recording"]["by"], "companion");
}

#[tokio::test]
async fn a_refusal_says_why() {
    let address = simulator().await;
    let refused = async |path: &str, args: Value| {
        let (status, answer) = post(address, path, args).await;
        assert_eq!(answer["ok"], false, "{answer}");
        assert!(!answer["error"]["message"].as_str().unwrap().is_empty(), "{answer}");
        (status, answer["error"]["code"].as_str().unwrap().to_owned())
    };
    let fade = |ms: u32| json!({"source": "post", "kind": "fade", "durationMs": ms});
    assert_eq!(refused("/program", fade(10_001)).await, (400, "bad_request".into()));
    assert_eq!(refused("/program", json!({"kind": "cut"})).await, (400, "bad_request".into()));
    assert_eq!(refused("/preview", json!({"source": "music"})).await, (404, "unknown_source".into()));
    assert_eq!(refused("/stop", json!({})).await, (404, "not_found".into()));

    post(address, "/program", json!({"source": "pre", "kind": "cut"})).await;
    post(address, "/program", fade(9_000)).await;
    let again = json!({"source": "pre", "kind": "fade"});
    assert_eq!(refused("/program", again).await, (409, "transition_active".into()));
    post(address, "/broadcast", json!({"on": true})).await;
    assert_eq!(refused("/preview", json!({"source": "test"})).await, (409, "in_service".into()));
}

#[tokio::test]
async fn only_our_own_pages_may_use_it() {
    let address = simulator().await;
    let cut = Some(json!({"source": "post", "kind": "cut"}));
    let from = async |page: &str, host: &str, path: &str| {
        let headers = format!("host: {host}\r\norigin: https://{page}\r\nx-client: companion\r\n");
        fetch(address, "POST", path, &headers, cut.clone()).await
    };
    let ours = "stream-snv.newlevel.media";
    let (status, text) = from("example.org", ours, "/api/v1/program").await;
    assert_eq!(status, 403);
    assert!(text.contains("foreign_page"), "{text}");
    assert_eq!(from("example.org", "example.org", "/api/v1/program").await.0, 403, "a name of theirs");
    assert_eq!(from(ours, ours, "/api/v1/program").await.0, 200);
    assert_eq!(from("example.org", ours, "/sim/disk").await.0, 403);
}

#[tokio::test]
async fn a_test_makes_things_happen() {
    let address = simulator().await;
    let mut client = Client::connect(address).await;
    client.hello("companion").await;
    client.until("all pictures", |s| s.sources.iter().all(|x| x.signal == Signal::Ok)).await;
    client.run("program", json!({"source": "post", "kind": "cut"})).await;
    client.run("broadcast", json!({"on": true})).await;
    client.run("recording", json!({"on": true})).await;
    client.until("live", |s| s.broadcast.state == OnAir::Live && s.recording.state == Writing::Writing).await;

    assert_eq!(pretend(address, "/sim/sources/post/signal", json!({"signal": "lost"})).await, 204);
    let state = client.until("lost", |s| s.sources[2].signal == Signal::Lost).await;
    assert!(state.sources.iter().all(|x| x.id == SourceId::Post || x.signal == Signal::Ok));
    assert_eq!(pretend(address, "/sim/restreamer", json!({"works": false})).await, 204);
    client.until("an outage", |s| s.broadcast.on && s.broadcast.state == OnAir::Retrying).await;
    assert_eq!(pretend(address, "/sim/disk", json!({"works": false})).await, 204);
    let state = client.until("a fault", |s| s.recording.state == Writing::Failed).await;
    assert!(state.alerts.iter().any(|alert| alert.code == AlertCode::NoPicture), "{:?}", state.alerts);

    pretend(address, "/sim/restreamer", json!({"works": true})).await;
    pretend(address, "/sim/disk", json!({"works": true})).await;
    client.until("much fits", |s| s.recording.fits_hours == Some(40)).await;
    assert_eq!(pretend(address, "/sim/disk/room", json!({"hours": 7})).await, 204);
    let state = client.until("little fits", |s| s.recording.fits_hours == Some(7)).await;
    assert!(state.alerts.iter().any(|alert| alert.code == AlertCode::DiskLow), "{:?}", state.alerts);
    client.until("live", |s| s.broadcast.state == OnAir::Live && s.recording.state == Writing::Writing).await;

    // What it does not know is refused, not passed over.
    for (path, body) in [
        ("/sim/sources/music/signal", json!({"signal": "ok"})),
        ("/sim/sources/post/signal", json!({"signal": "weak"})),
        ("/sim/disk", json!({"works": "maybe"})),
        ("/sim/disk/room", json!({"hours": -1})),
    ] {
        let status = pretend(address, path, body).await;
        assert!((400..500).contains(&status), "{path}: {status}");
    }
}

#[tokio::test]
async fn it_describes_itself() {
    let address = simulator().await;
    let api = get(address, "/api/v1/openapi.json").await;
    assert_eq!((&api["info"]["title"], &api["info"]["version"]), (&"streamer".into(), &"1.2.3".into()));
    assert!(api["info"]["description"].as_str().unwrap().contains("docs/API.md"));
    for path in ["preview", "take", "program", "broadcast", "recording"] {
        let post = &api["paths"][format!("/api/v1/{path}")]["post"];
        assert!(post["requestBody"].is_object(), "{path}: {post}");
        assert!(!post["summary"].as_str().unwrap().is_empty());
    }
    assert!(api["paths"]["/api/v1/inputs"]["get"]["responses"]["200"].is_object());
    let messages = get(address, "/api/v1/messages.json").await.to_string();
    for word in ["people_only", "broadcast", "no_signal", "rev"] {
        assert!(messages.contains(word), "{word}");
    }
}

#[tokio::test]
async fn it_says_what_comes_from_the_strih() {
    let address = simulator().await;
    let first = get(address, "/api/v1/inputs").await;
    assert_eq!(
        (&first["picture"]["from"], &first["picture"]["way"]),
        (&json!("strih-test"), &json!("jpeg-xs"))
    );
    let missing = json!({"picture": {"lost": 3}, "sound": {"lost": 480, "signal": "lost"}});
    assert_eq!(pretend(address, "/sim/inputs", missing).await, 204);
    let count = async |of: &str, what: &str| {
        let inputs = get(address, "/api/v1/inputs").await;
        assert_eq!(inputs["sinceMs"], first["sinceMs"]);
        inputs[of][what].clone()
    };
    let counted = async {
        while count("picture", "lost").await != 3 || count("picture", "received").await == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), counted).await.expect("they are not counted");
    assert_eq!(count("sound", "signal").await, "lost");
    assert!(count("sound", "lost").await.as_u64().unwrap() >= 480);
    // Nothing at all to say is no fault, and what it does not know is one.
    assert_eq!(pretend(address, "/sim/inputs", json!({})).await, 204);
    assert_eq!(count("sound", "signal").await, "lost", "what is not said stays");
    for body in [
        json!({"pictures": {"lost": 3}}),
        json!({"picture": {"missing": 3}}),
        json!({"sound": {"samples": 3}}),
        json!({"sound": {"signal": "late"}}),
        json!({"sound": {"signal": "weak"}}),
    ] {
        let status = pretend(address, "/sim/inputs", body.clone()).await;
        assert!((400..500).contains(&status), "{body}: {status}");
    }
    // That long the signal would have to be `lost`.
    for (pictures, samples, status) in [(14, 23_999, 204), (15, 0, 400), (0, 24_000, 400)] {
        let missing = json!({"picture": {"lost": pictures}, "sound": {"lost": samples}});
        assert_eq!(pretend(address, "/sim/inputs", missing).await, status, "{pictures} {samples}");
    }
}
