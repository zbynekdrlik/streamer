//! The simulator as a program: how it starts, ends, and starts again.

mod common;

use std::io::{BufRead, BufReader, Lines};
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Client, fetch, get, post};
use serde_json::json;
use st_api::{OnAir, Signal};

struct Program {
    process: Child,
    address: SocketAddr,
}

impl Program {
    /// Gives it once it listens.
    fn start(options: &[&str]) -> Self {
        Self::start_in(Path::new("."), options)
    }

    fn start_in(folder: &Path, options: &[&str]) -> Self {
        // Whoever stops reading must not stop the program.
        Self::spawn(Self::command(folder).args(options), |lines| {
            std::thread::spawn(move || lines.for_each(drop));
        })
    }

    fn command(folder: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-sim"));
        command.current_dir(folder).args(["--listen", "127.0.0.1:0"]).env_remove("RUST_LOG");
        command
    }

    /// `rest` gets what it says after that.
    fn spawn(command: &mut Command, rest: impl FnOnce(Lines<BufReader<ChildStdout>>)) -> Self {
        let mut process = command.stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let address = lines.find_map(|line| line.unwrap().split_once("listening at http://")?.1.parse().ok());
        rest(lines);
        Self { process, address: address.expect("it ended before it listened") }
    }

    /// As systemd does it.
    fn stop(&mut self) -> ExitStatus {
        let is_told = Command::new("kill").arg(self.process.id().to_string()).status().unwrap();
        assert!(is_told.success());
        let began = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status;
            }
            assert!(began.elapsed() < Duration::from_secs(10), "it does not end");
            sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn keep(path: &Path) -> [&str; 2] {
    ["--keep", path.to_str().unwrap()]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_start_goes_on_with_the_broadcast() {
    let folder = tempfile::tempdir().unwrap();
    let kept = folder.path().join("state");
    let mut program = Program::start(&keep(&kept));
    let state = get(program.address, "/api/v1/state").await;
    assert_eq!(state["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!((&state["box"], &state["fadeMs"]), (&"stream-sim".into(), &2000.into()));
    post(program.address, "/program", json!({"source": "pro", "kind": "cut"})).await;
    post(program.address, "/broadcast", json!({"on": true})).await;
    let mut client = Client::connect(program.address).await;
    client.until("live", |s| s.broadcast.state == OnAir::Live).await;

    // A page that stays open does not hold it up.
    let status = program.stop();
    assert!(status.success(), "{status}");
    drop(client);

    let program = Program::start(&keep(&kept));
    let mut client = Client::connect(program.address).await;
    let state = client.until("live again", |s| s.broadcast.state == OnAir::Live).await;
    assert_eq!(state.program, st_api::SourceId::Pro);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_when_nobody_takes_its_log() {
    let mut command = Program::command(Path::new("."));
    let mut program = Program::spawn(command.stderr(Stdio::piped()), drop);
    drop(program.process.stderr.take());
    // Each change of the settings is logged.
    for fade_ms in [700, 900] {
        let mut config = get(program.address, "/api/config").await;
        config["fadeMs"] = fade_ms.into();
        let body = Some(config);
        assert_eq!(fetch(program.address, "PUT", "/api/config", "if-match: *\r\n", body).await.0, 200);
    }
    assert_eq!(get(program.address, "/api/v1/state").await["fadeMs"], 900);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_folder_may_be_the_one_it_runs_in() {
    let folder = tempfile::tempdir().unwrap();
    let program = Program::start_in(folder.path(), &["--keep", "."]);
    let mut client = Client::connect(program.address).await;
    client.until("pictures", |s| s.sources.iter().all(|x| x.signal == Signal::Ok)).await;
    let began = Instant::now();
    while !folder.path().join("wanted.json").exists() {
        assert!(began.elapsed() < Duration::from_secs(10), "nothing is kept");
        sleep(Duration::from_millis(5));
    }
    sleep(Duration::from_millis(300));
    assert_eq!(get(program.address, "/api/v1/state").await["alerts"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_options_say_what_it_pretends_to_be() {
    let program = Program::start(&["--box", "stream-pp", "--people", "deck,tablet", "--fade-ms", "500"]);
    let state = get(program.address, "/api/v1/state").await;
    assert_eq!((&state["box"], &state["fadeMs"]), (&"stream-pp".into(), &500.into()));
    let mut client = Client::connect(program.address).await;
    let pro = json!({"source": "pro"});
    client.hello("companion").await;
    assert_eq!(client.run("preview", pro.clone()).await["error"]["code"], "people_only");
    client.hello("tablet").await;
    assert_eq!(client.run("preview", pro).await["ok"], true);
}

#[test]
fn an_address_that_is_taken_is_said() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-sim"));
    let output = command.args(["--listen", &address]).output().unwrap();
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains(&format!("cannot listen at {address}")), "{text}");
}
