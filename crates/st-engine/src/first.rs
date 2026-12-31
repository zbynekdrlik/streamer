//! The engine comes before the other programs of the computer.

use thread_priority::unix::{set_thread_priority_and_policy, thread_native_id};
use thread_priority::{RealtimeThreadSchedulePolicy, ThreadPriority, ThreadSchedulePolicy};
use tracing::{info, warn};

/// Above every program without such a priority, and below the clock of the network (dsync has 50).
const PRIORITY: u8 = 10;

/// From now on this thread, and each that begins from it, gets a processor before every program without such a priority.
/// When the computer does not allow it, the log says so and everything goes on without it. To be called before the first
/// thread begins.
pub fn first() {
    match ask() {
        Ok(()) => info!("the engine comes before the other programs"),
        Err(why) => warn!(
            "other programs can hold up the engine: {why}; it takes LimitRTPRIO={PRIORITY}, for user@.service too"
        ),
    }
}

fn ask() -> anyhow::Result<()> {
    let priority = ThreadPriority::Crossplatform(PRIORITY.try_into().map_err(anyhow::Error::msg)?);
    let by = ThreadSchedulePolicy::Realtime(RealtimeThreadSchedulePolicy::Fifo);
    Ok(set_thread_priority_and_policy(thread_native_id(), priority, by)?)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::sync::Arc;
    use std::thread;

    use super::*;

    /// How the thread that asks gets a processor: its priority, and by which rule (1 is `SCHED_FIFO`, 0 as every program).
    fn by() -> (u8, u8) {
        let stat = fs::read_to_string("/proc/thread-self/stat").unwrap();
        let after: Vec<&str> = stat.rsplit_once(')').unwrap().1.split_whitespace().collect();
        (after[37].parse().unwrap(), after[38].parse().unwrap())
    }

    /// The highest priority that this computer allows.
    fn allowed() -> u8 {
        let limits = fs::read_to_string("/proc/self/limits").unwrap();
        let line = limits.lines().find_map(|it| it.strip_prefix("Max realtime priority")).unwrap();
        line.split_whitespace().next().unwrap().parse().unwrap_or(99)
    }

    /// In its own process, as every test of nextest: it holds for all of it. CI allows it in one of its runs.
    #[test]
    fn a_thread_that_begins_later_comes_first_too_or_the_log_says_why_not() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        tracing_subscriber::fmt().with_ansi(false).with_writer(Arc::new(File::create(&path).unwrap())).init();
        assert_eq!(by(), (0, 0));
        first();
        let later = thread::spawn(|| thread::spawn(by).join().unwrap()).join().unwrap();
        let log = fs::read_to_string(&path).unwrap();
        if allowed() >= PRIORITY {
            assert_eq!((by(), later), ((PRIORITY, 1), (PRIORITY, 1)));
            assert!(log.contains("the engine comes before the other programs"), "{log}");
        } else {
            assert_eq!((by(), later), ((0, 0), (0, 0)));
            assert!(
                log.contains("other programs can hold up the engine") && log.contains("LimitRTPRIO=10"),
                "{log}"
            );
        }
    }

    #[test]
    fn the_unit_of_the_engine_asks_for_as_much() {
        let unit = include_str!("../../../systemd/streamer-engine.service");
        assert!(unit.lines().any(|line| line == format!("LimitRTPRIO={PRIORITY}")));
    }
}
