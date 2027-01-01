//! Alone in its program, because the log belongs to all of it.

mod common;

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use common::{fetch, get};

use st_api::Settings;
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use tokio::net::TcpListener;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// So that later somebody can find out who it was, and put it back.
#[tokio::test]
async fn a_change_of_the_settings_is_logged_with_who_and_what() {
    let log = Log::default();
    let to = log.clone();
    tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).init();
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
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let engine = Engine {
        link: simulator.link,
        ears: Ears::here(simulator.sounds),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::here(&simulator.backs),
        pulse: Pulse::pretended(simulator.computer),
    };
    let router = st_server::router("1", Identity::named("x"), engine, axum::Router::new());
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));

    let headers = "if-match: *\r\nx-client: dcontroller\r\n";
    for (fade_ms, status) in [(700, 200), (70_000, 400)] {
        let mut config = get(address, "/api/config").await;
        config["fadeMs"] = fade_ms.into();
        let body = Some(config);
        assert_eq!(fetch(address, "PUT", "/api/config", headers, body).await.0, status);
    }
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<_> = text.lines().filter(|line| line.contains("client=dcontroller 127.0.0.1")).collect();
    let [changed, refused] = lines[..] else { panic!("{text}") };
    let (new, before) = changed.split_once("before").unwrap();
    assert!(new.contains("700") && before.contains("200"), "{changed}");
    assert!(refused.contains("WARN") && refused.contains("70000"), "{refused}");
}
