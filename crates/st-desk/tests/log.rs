//! Alone in its program, because the log belongs to all of it.

use std::fs;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use st_core::{Now, Wanted};
use st_desk::Memory;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    fn count(&self, words: &str) -> usize {
        String::from_utf8_lossy(&self.0.lock().unwrap()).matches(words).count()
    }
}

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A full disk stays full for hours, and the log is on it too.
#[test]
fn a_disk_that_fails_for_long_is_logged_once() {
    let log = Log::default();
    let to = log.clone();
    tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).init();
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("state");
    fs::write(&state, "a file where the folder should be").unwrap();
    let (mut memory, _) = Memory::open(state.join("wanted.json")).unwrap();
    memory.keep(Wanted::default(), Now::default());
    sleep(Duration::from_millis(2_500));
    assert_eq!((log.count("cannot write"), log.count("is written again")), (1, 0));
    fs::remove_file(&state).unwrap();
    let began = Instant::now();
    while log.count("is written again") == 0 {
        assert!(began.elapsed() < Duration::from_secs(10), "it is not tried again");
        sleep(Duration::from_millis(10));
    }
    assert_eq!(log.count("cannot write"), 1);
}
