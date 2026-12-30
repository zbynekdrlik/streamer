//! The program where there is no nstack, as in CI. With it: `network.rs`.

use std::fs::{File, read_to_string};
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The multiview of the strih goes black, and the broadcast goes on. So it says why and waits.
#[test]
fn without_nstack_it_says_so_and_lives() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    let systemd = UnixDatagram::bind(path("systemd")).unwrap();
    systemd.set_read_timeout(Some(LIMIT)).unwrap();
    let log = File::create(path("log")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-ndi"));
    command.arg("--sights").arg(path("sights")).arg("--sounds").arg(path("sounds"));
    command.arg("--mark").arg(path("kept/nstack"));
    command.env("NSTACK_DIR", folder.path()).env("NOTIFY_SOCKET", path("systemd")).env_remove("RUST_LOG");
    let mut program = Program(command.stdout(log).spawn().unwrap());
    let heard = || {
        let mut word = [0; 64];
        let length = systemd.recv(&mut word).expect("systemd hears nothing");
        String::from_utf8_lossy(&word[..length]).trim().to_owned()
    };
    assert_eq!([heard(), heard(), heard()], ["READY=1", "WATCHDOG=1", "WATCHDOG=1"].map(String::from));
    let log = || read_to_string(path("log")).unwrap();
    let end = Instant::now() + LIMIT;
    while !log().contains("stream does not go out over NDI") {
        assert!(Instant::now() < end, "{}", log());
        sleep(Duration::from_millis(10));
    }
    assert!(program.0.try_wait().unwrap().is_none(), "{}", log());

    let id = program.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &id]).status().unwrap().success());
    let end = Instant::now() + Duration::from_secs(5);
    let ended = loop {
        if let Some(ended) = program.0.try_wait().unwrap() {
            break ended;
        }
        assert!(Instant::now() < end, "it does not end: {}", log());
        sleep(Duration::from_millis(10));
    };
    assert!(ended.success(), "{ended}: {}", log());
    assert!(!path("kept/nstack").exists(), "nstack is blamed for it");
}
