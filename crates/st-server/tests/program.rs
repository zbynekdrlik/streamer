//! The server as a program, with an engine at the other end of the socket that comes and goes.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use st_api::Settings;
use st_beside::back::{Back, Comes, Counts, backs};
use st_beside::ndi::{Goes, news};
use st_core::Setup;
use tokio::runtime::Runtime;

type Lines = std::io::Lines<BufReader<ChildStdout>>;

const SOON: Duration = Duration::from_secs(10);

struct Server {
    process: Child,
    address: SocketAddr,
}

impl Server {
    /// Gives it once it listens.
    fn start(folder: &Path) -> Self {
        Self::of(&mut Self::command(folder))
    }

    fn of(command: &mut Command) -> Self {
        // Whoever stops reading must not stop the program.
        Self::spawn(command, |lines| {
            std::thread::spawn(move || lines.for_each(drop));
        })
    }

    fn command(folder: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-server"));
        command.current_dir(folder).env_remove("RUST_LOG").stdout(Stdio::piped());
        command.args([
            "--listen",
            "127.0.0.1:0",
            "--link",
            "engine.sock",
            "--sounds",
            "sounds.sock",
            "--back",
            "back.sock",
            "--ndi",
            "ndi.sock",
            "--machine",
            "machine.json",
        ]);
        command
    }

    /// `rest` gets what it says after that.
    fn spawn(command: &mut Command, rest: impl FnOnce(Lines)) -> Self {
        let mut process = command.spawn().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let address = lines.find_map(|line| line.unwrap().split_once("listening at http://")?.1.parse().ok());
        rest(lines);
        Self { process, address: address.expect("it ended before it listened") }
    }

    fn fetch(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let mut connection = TcpStream::connect(self.address).unwrap();
        connection.set_read_timeout(Some(SOON)).unwrap();
        let length = body.len();
        write!(
            connection,
            "{method} {path} HTTP/1.1\r\nhost: here\r\nx-client: companion\r\nconnection: close\r\n\
             content-type: application/json\r\ncontent-length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).unwrap();
        let body = answer.split_once("\r\n\r\n").expect(&answer).1;
        (answer[9..12].parse().unwrap(), serde_json::from_str(body).expect(body))
    }

    fn until(&self, path: &str, is_so: impl Fn(u16, &Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let (status, body) = self.fetch("GET", path, "");
            if is_so(status, &body) {
                return body;
            }
            assert!(began.elapsed() < SOON, "{path}: {status} {body}");
            sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The log goes to journald, and that can end as well.
#[test]
fn it_goes_on_when_nobody_takes_its_log() {
    let folder = tempfile::tempdir().unwrap();
    let _engine = engine(folder.path());
    let mut command = Server::command(folder.path());
    let mut server = Server::spawn(command.stderr(Stdio::piped()), drop);
    drop(server.process.stderr.take());
    server.until("/api/v1/state", |status, _| status == 200);
    for source in ["test", "post"] {
        let cut = json!({"source": source, "kind": "cut"}).to_string();
        let (status, answer) = server.fetch("POST", "/api/v1/program", &cut);
        assert_eq!(status, 200, "{answer}");
    }
}

/// It is gone when the runtime is dropped.
fn engine(folder: &Path) -> Runtime {
    let runtime = Runtime::new().unwrap();
    let setup = Setup {
        version: "1.2.3".into(),
        box_name: "stream-test".into(),
        settings: Settings {
            fade_ms: 200,
            pre: "http://a/pre".into(),
            post: "http://a/post".into(),
            ..Settings::default()
        },
        people: vec!["companion".into()],
    };
    let inside = runtime.enter();
    let simulator = st_sim::start(setup, Some(folder.join("state"))).unwrap();
    let socket = wstack_state::bind(&folder.join("engine.sock")).unwrap();
    runtime.spawn(wstack_state::serve_socket(socket, simulator.link));
    drop(inside);
    runtime
}

#[test]
fn the_engine_comes_goes_and_comes_again() {
    let folder = tempfile::tempdir().unwrap();
    let machine = json!({"name": "stream-test", "addresses": ["10.0.0.7"]});
    std::fs::write(folder.path().join("machine.json"), machine.to_string()).unwrap();
    let server = Server::start(folder.path());

    let (status, alone) = server.fetch("GET", "/api/status", "");
    assert_eq!((status, &alone["health"]), (200, &json!("bad")), "{alone}");
    assert_eq!(alone["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(alone["machine"]["name"], "stream-test");
    assert_eq!(server.fetch("GET", "/api/v1/state", "").0, 503);

    let first = engine(folder.path());
    server.until("/api/v1/state", |status, _| status == 200);
    let cut = r#"{"source": "test", "kind": "cut"}"#;
    let (status, answer) = server.fetch("POST", "/api/v1/program", cut);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(server.until("/api/v1/state", |_, state| state["program"] == "test")["version"], "1.2.3");
    assert!(server.fetch("GET", "/api/v1/inputs", "").1["sinceMs"].is_u64());
    assert!(server.fetch("GET", "/api/v1/outputs", "").1["sinceMs"].is_u64());
    // What is on the air is on the disk a moment later.
    let began = Instant::now();
    while !std::fs::read_to_string(folder.path().join("state/wanted.json"))
        .is_ok_and(|it| it.contains("test"))
    {
        assert!(began.elapsed() < SOON, "nothing is kept");
        sleep(Duration::from_millis(20));
    }

    drop(first);
    server.until("/api/status", |_, status| status["health"] == "bad");

    let _second = engine(folder.path());
    server.until("/api/v1/state", |status, state| status == 200 && state["program"] == "test");
}

/// Has `systemctl` do this in place of the real one.
fn with_systemctl(folder: &Path, does: &str) -> Server {
    let (here, file) = (folder.join("bin"), folder.join("bin/systemctl"));
    std::fs::create_dir(&here).unwrap();
    std::fs::write(&file, format!("#!/bin/sh\n{does}\n")).unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
    let mut command = Server::command(folder);
    command.env("PATH", format!("{}:{}", here.display(), std::env::var("PATH").unwrap()));
    Server::of(&mut command)
}

/// dcontroller and the icon wait two seconds, and then they say that streamer is gone.
#[test]
fn a_status_comes_in_time_while_systemd_and_the_engine_hang() {
    let folder = tempfile::tempdir().unwrap();
    // Whoever connects is never taken.
    let _engine = UnixListener::bind(folder.path().join("engine.sock")).unwrap();
    let server = with_systemctl(folder.path(), "exec sleep 9");
    for _ in 0..2 {
        let began = Instant::now();
        let status = server.fetch("GET", "/api/status", "").1;
        assert!(began.elapsed() < Duration::from_millis(1_800), "{:?}", began.elapsed());
        let problems = status["problems"].as_array().unwrap();
        assert!(problems[0].as_str().unwrap().starts_with("Streamer neodpovedá"), "{status}");
        assert_eq!(problems[1], "Nedá sa zistiť, ako bežia programy streamera");
        sleep(Duration::from_secs(1));
    }
}

#[test]
fn the_status_says_when_a_program_ends_again_and_again_and_when_one_is_gone() {
    let folder = tempfile::tempdir().unwrap();
    let said = |restarts: u32| {
        let unit = |name: &str| {
            let state = "ActiveState=active\nSubState=running\nActiveEnterTimestamp=@7";
            format!("Id=streamer-{name}.service\nNRestarts={restarts}\n{state}\n")
        };
        let new = folder.path().join("new");
        std::fs::write(&new, ["engine", "out", "ndi", "pages", "view", "final"].map(unit).join("\n"))
            .unwrap();
        std::fs::rename(new, folder.path().join("said")).unwrap();
    };
    said(3);
    std::fs::write(folder.path().join("machine.json"), r#"{"name": "x", "addresses": []}"#).unwrap();
    let _engine = engine(folder.path());
    // They are stuck: whoever connects hears nothing.
    let _stuck = ["ndi.sock", "back.sock"].map(|it| UnixListener::bind(folder.path().join(it)).unwrap());
    let began = Instant::now();
    let server = with_systemctl(folder.path(), "exec cat said");
    server.until("/api/v1/state", |_, state| {
        state["sources"].as_array().is_some_and(|all| all.iter().all(|it| it["signal"] == "ok"))
    });
    let first = server.fetch("GET", "/api/status", "").1;
    assert_eq!((&first["health"], &first["problems"]), (&json!("ok"), &json!([])), "they may only be late");
    let gone = json!(["NDI neodpovedá", "Kontrola výstupu neodpovedá"]);
    let gone = server.until("/api/status", |_, status| status["problems"] == gone);
    assert_eq!(gone["health"], "warn");
    assert!(began.elapsed() >= Duration::from_secs(5), "{:?}", began.elapsed());

    said(5);
    let falls = server.until("/api/status", |_, status| status["problems"] != gone["problems"]);
    let problems: Vec<_> = falls["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(problems.len(), 6, "why each of them does not go is said once: {problems:?}");
    assert!(problems.iter().all(|it| it.ends_with("padá a spúšťa sa znova")), "{problems:?}");
}

/// The simulator behind it says that all is well, but here somebody else knows it.
#[test]
fn ndi_is_as_its_own_program_says() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = engine(folder.path());
    let server = Server::start(folder.path());
    let ndi = |outputs: &Value| outputs["ndi"].clone();
    let nothing = server.until("/api/v1/outputs", |status, _| status == 200);
    assert_eq!(ndi(&nothing), Value::Null, "nobody has said anything");

    let news = news();
    let inside = runtime.enter();
    let socket = wstack_state::bind(&folder.path().join("ndi.sock")).unwrap();
    let serves = runtime.spawn(st_beside::serve(socket, "news", news.clone()));
    drop(inside);
    let well = json!({"name": "HERE (stream)", "signal": "ok", "receivers": 3});
    let lost = json!({"name": "HERE (stream)", "signal": "lost", "receivers": 3, "error": "no nstack"});
    for (trouble, right) in [(None, well), (Some("no nstack".to_owned()), lost)] {
        let goes = Goes { name: "HERE (stream)".into(), receivers: 3, trouble };
        server.until("/api/v1/outputs", |_, outputs| {
            let _ = news.send(Arc::new(goes.clone()));
            ndi(outputs) == right
        });
    }
    // It hangs, and what it said last is no news any more. When it goes on, it is heard again.
    server.until("/api/v1/outputs", |_, outputs| ndi(outputs) == Value::Null);
    let goes = Goes { name: "HERE (stream)".into(), receivers: 1, trouble: None };
    let is_heard = |outputs: &Value| {
        let _ = news.send(Arc::new(goes.clone()));
        ndi(outputs)["receivers"] == 1
    };
    server.until("/api/v1/outputs", |_, outputs| is_heard(outputs));
    // The same when it ends.
    serves.abort();
    drop(news);
    server.until("/api/v1/outputs", |_, outputs| ndi(outputs) == Value::Null);
}

/// As long as its program is there.
#[test]
fn the_output_is_counted_as_it_comes_back() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = engine(folder.path());
    let server = Server::start(folder.path());
    let back = |outputs: &Value| outputs["back"].clone();
    let nothing = server.until("/api/v1/outputs", |status, _| status == 200);
    assert_eq!(back(&nothing), Value::Null, "nobody has said anything");

    let backs = backs();
    let inside = runtime.enter();
    let socket = wstack_state::bind(&folder.path().join("back.sock")).unwrap();
    let serves = runtime.spawn(st_beside::serve(socket, "output", backs.clone()));
    drop(inside);
    let counts = Counts { pictures: 9, missing: 1, late: 2, damaged: 3, silent: 4 * 48 + 47, unseen: 5 };
    let right = json!({
        "sinceMs": 7, "pictures": 9, "missing": 1, "late": 2, "damaged": 3, "silentMs": 4, "unseen": 5,
    });
    let froms = [(Comes::FromRestreamer, json!("restreamer")), (Comes::FromEngine, json!("engine"))];
    let times = [(0, 0), (5, 0), (6, 8)];
    for ((comes, from), (fault, unseen)) in froms.into_iter().chain([(Comes::No, Value::Null)]).zip(times) {
        server.until("/api/v1/outputs", |_, outputs| {
            let times = Back { fault_at_ms: fault, unseen_at_ms: unseen, ..Back::default() };
            let _ = backs.send(Arc::new(Back { since_ms: 7, comes, counts, ..times }));
            let mut now = back(outputs);
            let Some(now_has) = now.as_object_mut() else { return false };
            let mut has = |name: &str, at: u64| {
                now_has.remove(name).and_then(|it| it.as_u64()) == (at > 0).then_some(at)
            };
            let has_times = has("faultAtMs", fault) && has("unseenAtMs", unseen);
            let is_from = now_has.remove("from").unwrap_or_default() == from;
            is_from && has_times && now == right
        });
    }
    serves.abort();
    drop(backs);
    server.until("/api/v1/outputs", |_, outputs| back(outputs) == Value::Null);
}

#[test]
fn the_computer_is_there_without_an_engine() {
    let folder = tempfile::tempdir().unwrap();
    let mut command = Server::command(folder.path());
    let systemctl = folder.path().join("systemctl");
    let systemd = |does: &str| {
        // Nobody starts a file that is still written.
        let new = folder.path().join("new");
        std::fs::write(&new, format!("#!/bin/sh\n{does}\n")).unwrap();
        std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::rename(&new, &systemctl).unwrap();
    };
    // A systemd that knows one program.
    let knows = "[ \"$1\" = --user ] || exit 1\n\
        printf 'NRestarts=2\\nId=streamer-out.service\\nActiveState=active\\nSubState=running\\n\
        ActiveEnterTimestamp=@7\\n'";
    systemd(knows);
    let path = std::env::var("PATH").unwrap();
    let log = Arc::<Mutex<Vec<String>>>::default();
    let to = Arc::clone(&log);
    let server =
        Server::spawn(command.env("PATH", format!("{}:{path}", folder.path().display())), move |lines| {
            std::thread::spawn(move || {
                lines.map_while(Result::ok).for_each(|line| to.lock().unwrap().push(line))
            });
        });
    let is_told = |words: &str| log.lock().unwrap().iter().filter(|line| line.contains(words)).count();
    let (missing, again) = ("systemd does not say", "systemd says again");
    let (status, computer) = server.fetch("GET", "/api/v1/computer", "");
    assert_eq!(status, 200, "{computer}");
    let out = json!([{"id": "out", "state": "runs", "sinceMs": 7000, "restarts": 2}]);
    assert_eq!(computer["programs"], out);

    // One that refuses is no fault of the computer: nobody knows how the programs run.
    systemd("exit 1");
    let nobody_knows = |status: u16, computer: &Value| status == 200 && computer["programs"] == json!([]);
    server.until("/api/v1/computer", nobody_knows);
    // The same with one that hangs, and it does not stay.
    let number = folder.path().join("number");
    systemd(&format!("echo $$ > {}; exec sleep 60", number.display()));
    let began = Instant::now();
    while !number.exists() {
        server.until("/api/v1/computer", nobody_knows);
        assert!(began.elapsed() < SOON, "it is not asked again");
    }
    let process = format!("/proc/{}", std::fs::read_to_string(&number).unwrap().trim());
    while Path::new(&process).exists() {
        assert!(began.elapsed() < SOON, "{process} is still there");
        sleep(Duration::from_millis(20));
    }
    systemd(knows);
    server.until("/api/v1/computer", |_, computer| computer["programs"] == out);
    systemd("exit 1");
    server.until("/api/v1/computer", nobody_knows);
    // Each time it is said once.
    let began = Instant::now();
    while is_told(missing) < 2 {
        assert!(began.elapsed() < SOON, "{:?}", log.lock().unwrap());
        sleep(Duration::from_millis(20));
    }
    assert_eq!((is_told(missing), is_told(again)), (2, 1), "{:?}", log.lock().unwrap());
}

#[test]
fn it_says_how_it_is_started() {
    let output = Command::new(env!("CARGO_BIN_EXE_streamer-server")).output().unwrap();
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("--link <LINK>"), "{text}");
}

const NAME: &str = "page.newlevel.media";
/// The first of January 2090. Until then nobody is asked for another certificate.
const UNTIL: u64 = 3_786_912_000;

/// Keeps a certificate as the program does. Whoever trusts the file `trusted.pem` trusts it.
fn certificate(folder: &Path) {
    let mut wanted = rcgen::CertificateParams::new([NAME.to_owned()]).unwrap();
    wanted.not_after = rcgen::date_time_ymd(2090, 1, 1);
    let key = rcgen::KeyPair::generate().unwrap();
    let made = wanted.self_signed(&key).unwrap().pem();
    std::fs::write(folder.join("trusted.pem"), &made).unwrap();
    let made = wstack_https::Certificate::read(made + &key.serialize_pem(), NAME).unwrap();
    wstack_https::Store::new(&folder.join("tls")).keep_certificate(&made).unwrap();
}

/// The server with a public name, and where it is served under it.
fn public(folder: &Path) -> (Server, SocketAddr) {
    let mut command = Server::command(folder);
    // One that is free: the log says only which one was asked for.
    let secure = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    command.args([
        "--site",
        NAME,
        "--secure",
        &secure.to_string(),
        "--token",
        "token",
        "--certificate",
        "tls",
    ]);
    let (tell, told) = std::sync::mpsc::channel();
    let server = Server::spawn(&mut command, |lines| {
        std::thread::spawn(move || {
            for line in lines {
                if line.unwrap().contains("the port is open for every program") {
                    tell.send(()).unwrap();
                }
            }
        });
    });
    told.recv_timeout(SOON).expect("nothing is served over HTTPS");
    (server, secure)
}

#[test]
fn the_page_has_a_public_name_with_a_certificate() {
    let folder = tempfile::tempdir().unwrap();
    let _engine = engine(folder.path());
    certificate(folder.path());
    let (server, secure) = public(folder.path());
    let https = json!({"name": NAME, "until": UNTIL, "error": null});
    server.until("/api/status", |_, status| status["https"] == https);

    let port = secure.port();
    let mut browser = Command::new("curl");
    browser.current_dir(folder.path()).args(["--silent", "--show-error", "--cacert", "trusted.pem"]);
    browser.args(["--resolve", &format!("{NAME}:{port}:127.0.0.1")]);
    let answer = browser.arg(format!("https://{NAME}:{port}/api/v1/state")).output().unwrap();
    let state: Value = serde_json::from_slice(&answer.stdout).unwrap_or_else(|_| panic!("{answer:?}"));
    assert_eq!(state["box"], "stream-test");
}

#[test]
fn a_public_name_that_does_not_work_is_told_and_the_rest_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let _engine = engine(folder.path());
    let (server, _) = public(folder.path());
    let expected =
        format!("Stránka sa na adrese https://{NAME} neotvorí: v súbore token nie je kľúč ku Cloudflare");
    let is_told = |status: &Value| status["problems"].as_array().unwrap().contains(&json!(expected));
    server.until("/api/status", |_, status| is_told(status));
    server.until("/api/v1/state", |status, _| status == 200);

    // Whoever writes the options has forgotten the name itself.
    let mut command = Server::command(folder.path());
    command.args(["--token", "token", "--certificate", "tls", "--secure", "127.0.0.1:0", "--site"]);
    let server = Server::of(&mut command);
    server.until("/api/status", |_, status| status["https"]["error"].is_string());
    server.until("/api/v1/state", |status, _| status == 200);

    // Without a public name nothing is said of it.
    let status = Server::start(folder.path()).fetch("GET", "/api/status", "").1;
    assert!(status.get("https").is_none(), "{status}");
}
