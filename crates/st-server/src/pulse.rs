//! How the computer is, and the programs of streamer on it.

use std::io::{Error, Result};
use std::net::SocketAddr;
use std::process::Stdio;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use st_api::{Computer, Load, Program, ProgramId, Runs};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::{Mutex, oneshot, watch};
use tokio::time::{Instant, timeout};
use tracing::{info, warn};

/// All who ask within this time get the same answer, however many they are.
const FRESH: Duration = Duration::from_millis(900);
/// How busy the processor is counts from the look before. After this it would be that of a time long gone, so it is
/// looked at twice.
const STALE: Duration = Duration::from_secs(5);
/// The time between these two.
const BETWEEN: Duration = Duration::from_millis(200);
/// systemd answers at once. After this it hangs. dcontroller and the icon wait two seconds for a status with it.
const SYSTEMD: Duration = Duration::from_secs(1);
/// The same for the driver of the graphics card, for which only the page asks.
const PATIENCE: Duration = Duration::from_secs(2);
/// The program that keeps the clock answers at once as well.
const CLOCK: Duration = Duration::from_secs(1);
/// One that ended by itself twice within this time ends again and again, for as long after the last time.
const MINUTE: Duration = Duration::from_secs(60);

/// Looks how the computer is, when somebody asks. A copy is the same one.
#[derive(Clone)]
pub struct Pulse(Source);

#[derive(Clone)]
enum Source {
    Here(Arc<Here>),
    Pretended(watch::Receiver<Computer>),
}

/// This computer. How it is and how its programs run are asked for apart: a graphics card that hangs holds nobody up who
/// asks only for the programs.
#[derive(Default)]
struct Here {
    programs: Mutex<Programs>,
    computer: Mutex<Busy>,
    clock: Mutex<Clock>,
}

/// Whether the clock of this computer goes right, as the program says that keeps it.
#[derive(Default)]
struct Clock {
    /// Where it says so. Without one nobody knows.
    address: Option<SocketAddr>,
    last: Option<(Instant, Option<bool>)>,
}

#[derive(Default)]
struct Programs {
    last: Option<(Instant, Vec<Program>)>,
    ends: Vec<Ends>,
    /// Nobody knows how the programs run, and that is in the log.
    is_told: bool,
}

/// When a program ended by itself.
struct Ends {
    id: ProgramId,
    last: Instant,
    /// Until then it ends again and again.
    until: Option<Instant>,
}

#[derive(Default)]
struct Busy {
    last: Option<(Instant, rig_computer::Now)>,
    loads: Loads,
}

/// How busy and how hot it is. A thread of its own asks, because the driver of the graphics card can hang, and then it
/// may hold neither the page nor the end of this program.
#[derive(Default)]
struct Loads {
    /// It is with the thread while that asks. It is always the same one, so the card is opened once.
    computer: Option<rig_computer::Computer>,
    asked: Option<oneshot::Receiver<Loaded>>,
    /// Nobody answers, and that is in the log.
    is_told: bool,
}

impl Pulse {
    /// Of the computer on which this program runs. dsync says at `clock` whether its clock goes right.
    pub fn here(clock: SocketAddr) -> Self {
        let clock = Mutex::new(Clock { address: Some(clock), last: None });
        Self(Source::Here(Arc::new(Here { clock, ..Here::default() })))
    }

    /// Of one that is not there.
    pub fn pretended(computer: watch::Receiver<Computer>) -> Self {
        Self(Source::Pretended(computer))
    }

    /// One whose graphics card never answers.
    #[cfg(test)]
    pub(crate) async fn stuck() -> Self {
        let here = Here::default();
        std::mem::forget(here.computer.lock().await);
        Self(Source::Here(Arc::new(here)))
    }

    pub(crate) async fn now(&self) -> Computer {
        match &self.0 {
            Source::Here(here) => here.now().await,
            Source::Pretended(computer) => computer.borrow().clone(),
        }
    }

    /// Only how the programs run. None are known when systemd does not say it.
    pub(crate) async fn programs(&self) -> Vec<Program> {
        match &self.0 {
            Source::Here(here) => here.programs.lock().await.now().await,
            Source::Pretended(computer) => computer.borrow().programs.clone(),
        }
    }
}

impl Here {
    async fn now(&self) -> Computer {
        let programs = async { self.programs.lock().await.now().await };
        let loads = async { self.computer.lock().await.now().await };
        let clock = async { self.clock.lock().await.now().await };
        let (programs, loads, clock_locked) = tokio::join!(programs, loads, clock);
        let rig_computer::Now { processor, card, memory_percent, .. } = loads;
        let [processor, card] = [processor, card].map(load);
        Computer { processor, card, memory_percent, clock_locked, programs }
    }
}

impl Clock {
    async fn now(&mut self) -> Option<bool> {
        if let Some((at, last)) = self.last
            && at.elapsed() < FRESH
        {
            return last;
        }
        let now = match timeout(CLOCK, is_locked(self.address?)).await {
            Ok(Ok(now)) => now,
            Ok(Err(_)) | Err(_) => None,
        };
        let before = self.last.replace((Instant::now(), now)).map(|(_, before)| before);
        if before != Some(now) {
            match now {
                Some(true) => info!("the clock goes right"),
                Some(false) => warn!("the clock does not go right"),
                None => warn!("nobody says whether the clock goes right"),
            }
        }
        now
    }
}

/// It answers with an object, whatever is in it. None when it does not say it.
async fn is_locked(address: SocketAddr) -> Result<Option<bool>> {
    #[derive(Deserialize)]
    struct Status {
        is_locked: bool,
    }
    let mut asked = TcpStream::connect(address).await?;
    asked.write_all(format!("GET /status HTTP/1.0\r\nHost: {address}\r\n\r\n").as_bytes()).await?;
    let mut answer = String::new();
    asked.read_to_string(&mut answer).await?;
    let status = answer.split_once("\r\n\r\n").and_then(|(_, body)| serde_json::from_str(body).ok());
    Ok(status.map(|status: Status| status.is_locked))
}

impl Busy {
    async fn now(&mut self) -> rig_computer::Now {
        if let Some((at, last)) = self.last
            && at.elapsed() < FRESH
        {
            return last;
        }
        let is_stale = is_stale(self.last.map(|(at, _)| at.elapsed()));
        let now = self.loads.now(is_stale).await;
        self.last = Some((Instant::now(), now));
        now
    }
}

impl Programs {
    async fn now(&mut self) -> Vec<Program> {
        if let Some((at, last)) = &self.last
            && at.elapsed() < FRESH
        {
            return last.clone();
        }
        let said = timeout(SYSTEMD, ask()).await;
        let mut now = match said.unwrap_or_else(|_| Err(Error::other("it hangs"))) {
            Ok(said) => {
                if std::mem::take(&mut self.is_told) {
                    info!("systemd says again how the programs run");
                }
                programs(&said)
            }
            Err(e) => {
                if !std::mem::replace(&mut self.is_told, true) {
                    warn!("systemd does not say how the programs run: {e}");
                }
                Vec::new()
            }
        };
        self.remember(&mut now);
        self.last = Some((Instant::now(), now.clone()));
        now
    }

    /// One that ends again and again runs between two of its ends, and is not well for that.
    fn remember(&mut self, now: &mut [Program]) {
        let at = Instant::now();
        // After a longer time nobody knows when it was.
        let last = self.last.as_ref().filter(|(before, _)| at - *before < MINUTE);
        let last = last.map(|(_, programs)| &programs[..]).unwrap_or_default();
        for program in now {
            let was = last.iter().find(|it| it.id == program.id).map_or(program.restarts, |it| it.restarts);
            let known = self.ends.iter().position(|it| it.id == program.id).map(|n| self.ends.swap_remove(n));
            let ends = match (program.restarts.saturating_sub(was), known) {
                (0, None) => continue,
                (0, Some(known)) => known,
                (new, known) => {
                    let is_again = new > 1 || known.is_some_and(|it| at - it.last < MINUTE);
                    Ends { id: program.id, last: at, until: is_again.then(|| at + MINUTE) }
                }
            };
            let is_failing = ends.until.is_some_and(|until| at < until);
            if is_failing && matches!(program.state, Runs::Runs | Runs::Starts) {
                (program.state, program.since_ms) = (Runs::Fails, None);
            }
            self.ends.push(ends);
        }
    }
}

/// `ago` was the last look, if there was one.
fn is_stale(ago: Option<Duration>) -> bool {
    ago.is_none_or(|ago| ago > STALE)
}

impl Loads {
    async fn now(&mut self, mut is_stale: bool) -> rig_computer::Now {
        loop {
            // Whoever asked did not wait for the answer. It says how it was then, perhaps hours ago.
            let is_late = self.asked.is_some();
            let computer = &mut self.computer;
            let asked =
                self.asked.get_or_insert_with(|| ask_loads(computer.take().unwrap_or_default(), is_stale));
            let Ok(answer) = timeout(PATIENCE, asked).await else {
                if !std::mem::replace(&mut self.is_told, true) {
                    warn!("nobody says how busy the computer is, the driver of the graphics card may hang");
                }
                return rig_computer::Now::default();
            };
            self.asked = None;
            if std::mem::take(&mut self.is_told) {
                info!("it is known again how busy the computer is");
            }
            let (computer, now) = answer.expect("the thread does not end without an answer");
            self.computer = Some(computer);
            if !is_late {
                return now;
            }
            is_stale = true;
        }
    }
}

type Loaded = (rig_computer::Computer, rig_computer::Now);

fn ask_loads(mut computer: rig_computer::Computer, is_stale: bool) -> oneshot::Receiver<Loaded> {
    let (tell, asked) = oneshot::channel();
    thread::spawn(move || {
        if is_stale {
            computer.now();
            thread::sleep(BETWEEN);
        }
        let now = computer.now();
        // Nobody waits for it when the program ends.
        let _ = tell.send((computer, now));
    });
    asked
}

fn load(it: rig_computer::Load) -> Load {
    Load { percent: it.percent, celsius: it.celsius }
}

pub(crate) fn unit(program: ProgramId) -> &'static str {
    match program {
        ProgramId::Engine => "streamer-engine.service",
        ProgramId::Out => "streamer-out.service",
        ProgramId::Ndi => "streamer-ndi.service",
        ProgramId::Pages => "streamer-pages.service",
        ProgramId::View => "streamer-view.service",
        ProgramId::Final => "streamer-final.service",
        ProgramId::Unknown => "",
    }
}

/// What systemd says of all programs.
async fn ask() -> Result<String> {
    let mut systemctl = Command::new("systemctl");
    systemctl.args(["--user", "show", "--timestamp=unix"]);
    systemctl.arg("--property=Id,ActiveState,SubState,ActiveEnterTimestamp,NRestarts");
    systemctl.args(ProgramId::ALL.map(unit)).stdin(Stdio::null()).kill_on_drop(true);
    let answer = systemctl.output().await?;
    if !answer.status.success() {
        return Err(Error::other(String::from_utf8_lossy(&answer.stderr).trim().to_owned()));
    }
    Ok(String::from_utf8_lossy(&answer.stdout).into_owned())
}

/// It says a few lines of each, and an empty one between two. One that is not installed is `inactive`.
fn programs(said: &str) -> Vec<Program> {
    let units: Vec<_> = said.split("\n\n").collect();
    let program = |id| {
        let lines = units.iter().find(|lines| field(lines, "Id") == Some(unit(id)))?;
        let state = match (field(lines, "ActiveState")?, field(lines, "SubState")?) {
            ("active" | "reloading", _) => Runs::Runs,
            // One that hung is ended by systemd, which can take a while.
            ("deactivating", "stop-watchdog" | "final-watchdog")
            | ("failed", _)
            | ("activating", "auto-restart" | "auto-restart-queued") => Runs::Fails,
            ("activating", _) => Runs::Starts,
            _ => Runs::Off,
        };
        let since_s: Option<u64> =
            field(lines, "ActiveEnterTimestamp").and_then(|at| at.strip_prefix('@')?.parse().ok());
        let since_ms = since_s.filter(|_| state == Runs::Runs).map(|since| since * 1000);
        let restarts = field(lines, "NRestarts")?.parse().ok()?;
        Some(Program { id, state, since_ms, restarts })
    };
    ProgramId::ALL.into_iter().filter_map(program).collect()
}

fn field<'a>(lines: &'a str, name: &str) -> Option<&'a str> {
    lines.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As systemd 255 says it.
    fn said(unit: &str, active: &str, sub: &str, since: &str, restarts: u32) -> String {
        format!(
            "NRestarts={restarts}\nId={unit}\nActiveState={active}\nSubState={sub}\nActiveEnterTimestamp={since}\n"
        )
    }

    #[test]
    fn the_programs_are_as_systemd_says() {
        let all = [
            said("streamer-out.service", "activating", "auto-restart", "@1798595013", 4),
            said("streamer-engine.service", "active", "running", "@1798595013", 2),
            said("streamer-ndi.service", "activating", "start", "", 0),
            said("streamer-pages.service", "inactive", "dead", "@1798595013", 0),
            said("streamer-view.service", "failed", "failed", "", 1),
        ];
        let program = |id, state, since_ms, restarts| Program { id, state, since_ms, restarts };
        let right = [
            program(ProgramId::Engine, Runs::Runs, Some(1_798_595_013_000), 2),
            program(ProgramId::Out, Runs::Fails, None, 4),
            program(ProgramId::Ndi, Runs::Starts, None, 0),
            program(ProgramId::Pages, Runs::Off, None, 0),
            program(ProgramId::View, Runs::Fails, None, 1),
        ];
        assert_eq!(programs(&all.join("\n")), right);
        let others = [
            said("streamer-engine.service", "reloading", "reload", "@7", 0),
            said("streamer-out.service", "activating", "auto-restart-queued", "", 1),
            said("streamer-ndi.service", "deactivating", "stop-sigterm", "@7", 0),
            said("streamer-pages.service", "deactivating", "stop-watchdog", "@7", 3),
            said("streamer-view.service", "deactivating", "final-watchdog", "@7", 0),
            said("streamer-server.service", "active", "running", "@7", 0),
        ];
        let right = [
            program(ProgramId::Engine, Runs::Runs, Some(7000), 0),
            program(ProgramId::Out, Runs::Fails, None, 1),
            program(ProgramId::Ndi, Runs::Off, None, 0),
            program(ProgramId::Pages, Runs::Fails, None, 3),
            program(ProgramId::View, Runs::Fails, None, 0),
        ];
        assert_eq!(programs(&others.join("\n")), right);
        assert_eq!(programs(""), []);
    }

    #[tokio::test(start_paused = true)]
    async fn many_who_ask_look_once() {
        let known = Computer {
            programs: vec![Program {
                id: ProgramId::Engine,
                state: Runs::Starts,
                since_ms: None,
                restarts: 77,
            }],
            processor: Load { percent: Some(177), celsius: None },
            memory_percent: Some(178),
            clock_locked: Some(false),
            ..Computer::default()
        };
        let loads = rig_computer::Now {
            processor: rig_computer::Load { percent: Some(177), celsius: None },
            memory_percent: Some(178),
            ..rig_computer::Now::default()
        };
        let here = Here {
            programs: Mutex::new(Programs {
                last: Some((Instant::now(), known.programs.clone())),
                is_told: true,
                ..Programs::default()
            }),
            computer: Mutex::new(Busy { last: Some((Instant::now(), loads)), ..Busy::default() }),
            clock: Mutex::new(Clock { address: None, last: Some((Instant::now(), Some(false))) }),
        };
        tokio::time::advance(Duration::from_millis(899)).await;
        assert_eq!(here.now().await, known);
        tokio::time::advance(Duration::from_millis(1)).await;
        let asked = Instant::now();
        let now = here.now().await;
        assert_ne!((&now.programs, now.processor), (&known.programs, known.processor));
        assert_eq!(now.clock_locked, None, "nobody is there to ask");
        // Whatever systemd and the computer said, that is the newest now.
        assert!(here.programs.lock().await.last.as_ref().is_some_and(|(at, _)| *at >= asked));
        assert!(here.computer.lock().await.last.is_some_and(|(at, _)| at >= asked));
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_ends_again_and_again_fails_also_while_it_runs() {
        let mut programs = Programs::default();
        let mut look = async |after_s: u64, state: Runs, restarts: u32| {
            tokio::time::advance(Duration::from_secs(after_s)).await;
            let other = Program { id: ProgramId::Out, state: Runs::Runs, since_ms: Some(1), restarts: 0 };
            let mut now = [Program { id: ProgramId::Pages, state, since_ms: Some(7), restarts }, other];
            programs.remember(&mut now);
            programs.last = Some((Instant::now(), now.into()));
            assert_eq!(now[1], other);
            (now[0].state, now[0].since_ms)
        };
        let (runs, fails) = ((Runs::Runs, Some(7)), (Runs::Fails, None));
        assert_eq!(look(0, Runs::Runs, 5).await, runs, "nobody knows when that was");
        assert_eq!(look(59, Runs::Runs, 6).await, runs, "once is over");
        assert_eq!(look(59, Runs::Runs, 7).await, fails);
        assert_eq!(look(0, Runs::Starts, 7).await, fails);
        assert_eq!(look(0, Runs::Off, 7).await, (Runs::Off, Some(7)), "somebody stopped it");
        assert_eq!(look(59, Runs::Runs, 7).await, fails);
        assert_eq!(look(1, Runs::Runs, 7).await, runs, "the last one was a minute ago");
        assert_eq!(look(60, Runs::Runs, 9).await, runs, "nobody knows when that was either");
        assert_eq!(look(1, Runs::Runs, 11).await, fails, "twice between two looks");
        assert_eq!(look(1, Runs::Runs, 0).await, fails, "it was started by hand");
        assert_eq!(look(59, Runs::Runs, 0).await, runs);
        // It hangs after each start until its watchdog ends it.
        assert_eq!(look(33, Runs::Runs, 1).await, runs);
        for restarts in 2..5 {
            assert_eq!(look(33, Runs::Runs, restarts).await, fails);
            assert_eq!(look(0, Runs::Runs, restarts).await, fails);
        }
        assert_eq!(look(30, Runs::Runs, 4).await, fails);
        assert_eq!(look(30, Runs::Runs, 5).await, runs, "a minute after the last one");
    }

    /// A computer in a folder: how long its cores were busy and how long idle, and a hot sensor of the processor.
    struct Pretended(tempfile::TempDir);

    impl Pretended {
        fn new() -> Self {
            let folder = Self(tempfile::tempdir().unwrap());
            for (file, text) in [("name", "k10temp"), ("temp1_label", "Tctl"), ("temp1_input", "61875")] {
                folder.write(&format!("sys/class/hwmon/hwmon3/{file}"), text);
            }
            folder.write("sys/class/drm/card1/device/gpu_busy_percent", "41");
            std::fs::create_dir(folder.0.path().join("proc")).unwrap();
            folder
        }

        fn write(&self, file: &str, text: &str) {
            let at = self.0.path().join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }

        fn cores(&self, busy: u32, idle: u32) {
            self.write("proc/stat", &format!("cpu  {busy} 0 0 {idle} 0 0 0 0"));
        }

        fn loads(&self) -> Loads {
            Loads { computer: Some(rig_computer::Computer::at(self.0.path())), ..Loads::default() }
        }
    }

    #[tokio::test]
    async fn the_processor_is_as_busy_as_since_the_look_before() {
        let folder = Pretended::new();
        let mut loads = folder.loads();
        folder.cores(100, 100);
        let first = loads.now(false).await;
        assert_eq!(load(first.processor), Load { percent: None, celsius: Some(61) });
        assert_eq!(load(first.card), Load { percent: Some(41), celsius: None });
        folder.cores(130, 170);
        assert_eq!(loads.now(false).await.processor.percent, Some(30));
        let busy = Mutex::new(Busy { loads: folder.loads(), ..Busy::default() });
        let here = Here { computer: busy, ..Here::default() };
        assert_eq!(here.now().await.card.percent, Some(41));
        // After a pause only what happens between two looks counts, and here that is nothing.
        folder.cores(930, 170);
        let asked = Instant::now();
        assert_eq!(loads.now(true).await.processor.percent, None);
        assert!(asked.elapsed() >= BETWEEN);
    }

    #[tokio::test]
    async fn whoever_asks_for_the_first_time_or_after_a_pause_hears_how_busy_it_is() {
        // The real one, on which something happens all the time.
        let here = Here::default();
        assert!(here.now().await.processor.percent.is_some());
        here.computer.lock().await.last.as_mut().unwrap().0 -= STALE + FRESH;
        let asked = Instant::now();
        assert!(here.now().await.processor.percent.is_some());
        assert!(asked.elapsed() >= BETWEEN);
    }

    /// Answers each question with the next of these.
    async fn dsync(answers: &'static [&'static str]) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for text in answers {
                let (mut asked, _) = listener.accept().await.unwrap();
                let mut question = [0; 4096];
                let length = asked.read(&mut question).await.unwrap();
                assert!(question[..length].starts_with(b"GET /status HTTP/1.0\r\n"));
                asked.write_all(format!("HTTP/1.0 200 OK\r\n\r\n{text}").as_bytes()).await.unwrap();
            }
        });
        address
    }

    #[tokio::test]
    async fn who_keeps_the_clock_says_whether_it_goes_right() {
        let (told, _here) = listen();
        const LOCKED: &str = r#"{"offset_ns": 5, "is_locked": true}"#;
        let address = dsync(&[LOCKED, LOCKED, r#"{"is_locked": false}"#, "{}"]).await;
        let mut clock = Clock { address: Some(address), last: None };
        let mut said = Vec::new();
        for _ in 0..5 {
            said.push(clock.now().await);
            assert_eq!(clock.now().await, said[said.len() - 1], "many who ask, ask once");
            clock.last.as_mut().unwrap().0 -= FRESH;
        }
        assert_eq!(said, [Some(true), Some(true), Some(false), None, None]);
        // Each is told when it begins.
        assert_eq!([": the clock goes right", "does not go right", "nobody says"].map(told), [1, 1, 1]);
    }

    #[tokio::test]
    async fn the_computer_is_asked_where_its_clock_is_said_to_be() {
        let address = dsync(&[r#"{"is_locked": true}"#]).await;
        assert_eq!(Pulse::here(address).now().await.clock_locked, Some(true));
    }

    #[test]
    fn a_look_is_stale_when_nobody_asked_for_a_while() {
        let second = Duration::from_secs(1);
        let looks = [None, Some(second), Some(STALE), Some(STALE + second)];
        assert_eq!(looks.map(is_stale), [true, false, false, true]);
    }

    #[derive(Clone, Default)]
    struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            std::io::Write::write(&mut *self.0.lock().unwrap(), bytes)
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    /// How often the log says something from now on, as long as the second one lives.
    fn listen() -> (impl Fn(&str) -> usize, tracing::subscriber::DefaultGuard) {
        let log = Log::default();
        let to = log.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).finish();
        let here = tracing::subscriber::set_default(subscriber);
        let told = move |words: &str| {
            String::from_utf8(log.0.lock().unwrap().clone()).unwrap().matches(words).count()
        };
        (told, here)
    }

    #[tokio::test]
    async fn a_driver_that_hangs_is_asked_once_and_heard_when_it_answers() {
        let (told, _here) = listen();
        let folder = Pretended::new();
        let pipe = folder.0.path().join("proc/stat");
        // Whoever reads it waits until somebody writes.
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let mut loads = folder.loads();
        for _ in 0..2 {
            assert_eq!(loads.now(false).await, rig_computer::Now::default());
            assert!(loads.computer.is_none());
            assert_eq!(told("nobody says how busy the computer is"), 1);
        }
        let (hangs, answers) = (folder.0.path().join("hangs"), pipe);
        std::fs::rename(&answers, &hangs).unwrap();
        folder.cores(100, 100);
        std::fs::write(&hangs, "cpu  1 0 0 1 0 0 0 0").unwrap();
        // What it says now is how it was when it was asked, so it is asked again.
        let asked = Instant::now();
        assert_eq!(loads.now(false).await.processor.celsius, Some(61));
        assert!(asked.elapsed() >= BETWEEN);
        assert!(loads.computer.is_some());
        loads.now(false).await;
        assert_eq!(told("it is known again how busy the computer is"), 1);
        assert_eq!(told("nobody says"), 1);
    }
}
