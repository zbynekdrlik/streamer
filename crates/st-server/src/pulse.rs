//! How the computer is, and the programs of streamer on it.

use std::io::{Error, Result};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use st_api::{Computer, Load, Program, ProgramId, Runs};
use tokio::process::Command;
use tokio::sync::{Mutex, watch};
use tokio::time::{Instant, timeout};
use tracing::{info, warn};

/// All who ask within this time get the same answer, however many they are.
const FRESH: Duration = Duration::from_millis(900);
/// systemd answers at once. After this it hangs.
const PATIENCE: Duration = Duration::from_secs(2);

/// Looks how the computer is, when somebody asks. A copy is the same one.
#[derive(Clone)]
pub struct Pulse(Source);

#[derive(Clone)]
enum Source {
    Here(Arc<Mutex<Here>>),
    Pretended(watch::Receiver<Computer>),
}

/// This computer.
#[derive(Default)]
struct Here {
    last: Option<(Instant, Computer)>,
    /// Nobody knows how the programs run, and that is in the log.
    is_told: bool,
}

impl Pulse {
    /// Of the computer on which this program runs.
    pub fn here() -> Self {
        Self(Source::Here(Arc::default()))
    }

    /// Of one that is not there.
    pub fn pretended(computer: watch::Receiver<Computer>) -> Self {
        Self(Source::Pretended(computer))
    }

    pub(crate) async fn now(&self) -> Computer {
        match &self.0 {
            Source::Here(here) => here.lock().await.now().await,
            Source::Pretended(computer) => computer.borrow().clone(),
        }
    }
}

impl Here {
    async fn now(&mut self) -> Computer {
        if let Some((at, last)) = &self.last
            && at.elapsed() < FRESH
        {
            return last.clone();
        }
        let programs = match timeout(PATIENCE, ask()).await.unwrap_or_else(|_| Err(Error::other("it hangs")))
        {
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
        let now = Computer { processor: Load::default(), card: Load::default(), programs };
        self.last = Some((Instant::now(), now.clone()));
        now
    }
}

fn unit(program: ProgramId) -> &'static str {
    match program {
        ProgramId::Engine => "streamer-engine.service",
        ProgramId::Out => "streamer-out.service",
        ProgramId::Ndi => "streamer-ndi.service",
        ProgramId::Pages => "streamer-pages.service",
        ProgramId::View => "streamer-view.service",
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
            ..Computer::default()
        };
        let mut here = Here { last: Some((Instant::now(), known.clone())), is_told: true };
        tokio::time::advance(Duration::from_millis(899)).await;
        assert_eq!(here.now().await, known);
        tokio::time::advance(Duration::from_millis(1)).await;
        assert_ne!(here.now().await, known);
        // Whatever systemd said, that is the newest now.
        assert_eq!(here.last.as_ref().map(|(at, _)| *at), Some(Instant::now()));
    }
}
