//! Alone in its program, because the log belongs to all of it.

use std::io::{Result, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use recording_file::Folder;
use st_out::{Writer, run};
use tokio::time::sleep;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// It is tried ten times a second, and the engine can be off for days.
#[tokio::test(start_paused = true)]
async fn an_engine_that_is_not_there_is_told_once() {
    let log = Log::default();
    let to = log.clone();
    tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).init();
    let folder = tempfile::tempdir().unwrap();
    let writer = Writer::new(Folder::new(folder.path()), 0, (64, 32));
    run(&folder.path().join("none.sock"), writer, sleep(Duration::from_secs(60))).await;
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert_eq!(log.matches("the engine is not there").count(), 1, "{log}");
}
