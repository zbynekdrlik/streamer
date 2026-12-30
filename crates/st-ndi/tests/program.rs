//! The program without nstack, which CI does not have, and with one that is played. With the real one: `network.rs`.

use std::fs::{File, read_to_string, write};
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::{Duration, Instant};

use st_beside::hear;
use st_beside::ndi::Goes;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

struct Program(Child);

impl Program {
    /// Nobody plays an engine for it. Both sockets, the mark and the log are in the folder, and nstack if there is one.
    fn start(folder: &Path) -> Self {
        let path = |name: &str| folder.join(name);
        let log = File::create(path("log")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-ndi"));
        command.arg("--sights").arg(path("sights")).arg("--sounds").arg(path("sounds"));
        command.arg("--news").arg(path("news")).arg("--mark").arg(path("kept/nstack"));
        command.env("NSTACK_DIR", folder).env("NOTIFY_SOCKET", path("systemd")).env_remove("RUST_LOG");
        Self(command.stdout(log).spawn().unwrap())
    }

    fn ends_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if let Some(ended) = self.0.try_wait().unwrap() {
                return Some(ended);
            }
            sleep(Duration::from_millis(10));
        }
        None
    }
}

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
    let mut program = Program::start(folder.path());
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
    // Whoever asks hears the same, again and again.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let goes: Goes = runtime.block_on(async {
        let mut news = tokio::net::UnixStream::connect(path("news")).await.unwrap();
        let next = timeout(LIMIT, hear(&mut news)).await.expect("it says nothing");
        next.unwrap().expect("it hangs up")
    });
    let computer = read_to_string("/proc/sys/kernel/hostname").unwrap().trim().to_uppercase();
    assert_eq!((goes.name, goes.receivers), (format!("{computer} (stream)"), 0));
    assert!(goes.trouble.is_some_and(|why| log().contains(&why)), "{}", log());

    let id = program.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &id]).status().unwrap().success());
    let ended = program.ends_within(Duration::from_secs(5));
    assert!(ended.is_some_and(|it| it.success()), "{ended:?}: {}", log());
    assert!(!path("kept/nstack").exists(), "nstack is blamed for it");
}

/// An nstack that never comes back from its first picture.
const HANGS: &str = r#"
    #include <unistd.h>
    void NDIlib_send_send_video_v2(void *sender, void *picture) { for (;;) pause(); }
    void NDIlib_send_send_audio_v3(void *sender, void *sound) {}
    #define IS_THERE(name) long NDIlib_##name(void) { return 1; }
    IS_THERE(initialize) IS_THERE(destroy) IS_THERE(send_create) IS_THERE(send_destroy)
    IS_THERE(send_get_no_connections) IS_THERE(send_send_video_async_v2)
    IS_THERE(find_create_v2) IS_THERE(find_destroy) IS_THERE(find_wait_for_sources) IS_THERE(find_get_current_sources)
    IS_THERE(recv_create_v3) IS_THERE(recv_destroy) IS_THERE(recv_capture_v3) IS_THERE(recv_free_video_v2)
    IS_THERE(recv_free_audio_v3) IS_THERE(recv_send_metadata) IS_THERE(recv_get_performance)
"#;

/// The next start sees by the mark that it has to wait before it tries nstack again. Else it would hang at once.
#[test]
fn an_nstack_that_hangs_ends_it_and_keeps_its_mark() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    write(path("nstack.c"), HANGS).unwrap();
    let mut compiler = Command::new("cc");
    compiler.args(["-w", "-shared", "-fPIC", "-Wl,-z,nodelete", "-o"]);
    let made = compiler.args([path("libnstack.so"), path("nstack.c")]).status();
    assert!(made.expect("cc, which cargo needs too").success());
    let ended = Program::start(folder.path()).ends_within(LIMIT);
    let log = read_to_string(path("log")).unwrap();
    assert!(ended.is_some_and(|it| !it.success()), "{ended:?}: {log}");
    assert!(path("kept/nstack").exists(), "{log}");
    // Nobody listens to its words for systemd here. That is told, and not again each second.
    assert_eq!(log.matches("systemd does not hear").count(), 1, "{log}");
}
