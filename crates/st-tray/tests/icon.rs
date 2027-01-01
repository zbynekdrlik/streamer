//! The icon beside the real server, on a desktop of its own. What its menu does is tested in wstack.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use st_api::Settings;
use st_beside::sound::sounds;
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use st_sim::{Pretended, Simulator};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};
use zbus::connection::Builder;
use zbus::{Connection, OwnedVariant, Structure};

const LONG: Duration = Duration::from_secs(10);

/// Gives also its address.
async fn streamer() -> (Simulator, String) {
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: "stream-test".into(),
        settings: Settings {
            fade_ms: 200,
            pre: "http://a/pre".into(),
            post: "http://a/post".into(),
            ..Settings::default()
        },
        people: vec![],
    };
    let simulator = st_sim::start(setup, None).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let engine = Engine {
        link: simulator.link.clone(),
        ears: Ears::here(sounds()),
        eyes: Eyes::to(None, None),
        ndi: None,
        returns: Returns::here(&simulator.backs),
        pulse: Pulse::pretended(simulator.computer.clone()),
    };
    let beside = st_sim::control(simulator.pretend.clone(), simulator.pages.clone());
    let router = st_server::router("1.2.3", Identity::named("stream-test"), engine, beside);
    tokio::spawn(st_server::serve(listener, router, std::future::pending()));
    (simulator, address)
}

/// Starts a program that ends with the test. Gives also its first line.
async fn start(program: &str, args: &[&str]) -> (Child, String) {
    let mut command = Command::new(program);
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = command.spawn().unwrap_or_else(|e| panic!("{program}: {e}"));
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = timeout(LONG, lines.next_line()).await.expect("it says nothing").unwrap();
    // Without a reader it would end at its next line.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    (child, line.unwrap_or_else(|| panic!("{program} ended")))
}

/// The first line of the icon's menu, as a bar reads it.
async fn line(bus: &Connection) -> Option<String> {
    type Line = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);
    let names = zbus::fdo::DBusProxy::new(bus).await.unwrap().list_names().await.unwrap();
    let menu = "/org/ayatana/NotificationItem/tray_icon_tray_app_streamer_tray/Menu";
    let ask = (0, 1, Vec::<&str>::new());
    for name in names {
        let said = bus.call_method(Some(&name), menu, Some("com.canonical.dbusmenu"), "GetLayout", &ask);
        let Ok(said) = said.await else { continue };
        let (_, (_, _, lines)): (u32, Line) = said.body().deserialize().unwrap();
        let first = Structure::try_from(lines.into_iter().next()?).unwrap();
        let (_, first, _): Line = first.try_into().unwrap();
        return Some(first.get("label")?.clone().try_into().unwrap());
    }
    None
}

async fn until(bus: &Connection, wanted: &str) {
    let mut seen = None;
    let is_there = async {
        while seen.as_deref() != Some(wanted) {
            sleep(Duration::from_millis(50)).await;
            seen = line(bus).await;
        }
    };
    if timeout(LONG, is_there).await.is_err() {
        panic!("the icon says {seen:?} and not {wanted:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_says_how_streamer_is() {
    let (simulator, server) = streamer().await;
    let folder = tempfile::tempdir().unwrap();
    let (_screen, number) = start("Xvfb", &["-displayfd", "1", "-noreset", "-nolisten", "tcp"]).await;
    let (_daemon, address) = start("dbus-daemon", &["--session", "--nofork", "--print-address"]).await;
    let bus = Builder::address(address.as_str()).method_timeout(Duration::from_secs(1));
    let bus = bus.build().await.unwrap();
    let mut icon = Command::new(env!("CARGO_BIN_EXE_streamer-tray"));
    icon.args(["--server", &server])
        .env("DISPLAY", format!(":{number}"))
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .env("XDG_RUNTIME_DIR", folder.path())
        // Without them it would start more programs on this bus.
        .envs([("NO_AT_BRIDGE", "1"), ("GIO_USE_VFS", "local")])
        .env_remove("WAYLAND_DISPLAY")
        .kill_on_drop(true);
    let _icon = icon.spawn().unwrap();
    until(&bus, "streamer 1.2.3 beží").await;

    simulator.pretend.send(Pretended::Room(1)).await.unwrap();
    until(&bus, "streamer: Na záznam ostáva miesto už len na 1 h").await;
}
