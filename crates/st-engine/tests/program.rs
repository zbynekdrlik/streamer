//! The whole program with a played strih. It needs a card that encodes H.264, and without `--release` it is too slow:
//! `cargo nextest run --release -p st-engine --test program`.

use std::net::UdpSocket;
use std::num::NonZeroU32;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use camera_box_jxs::jxs_send::{BppMode, JxsSender, LinkConfig, RawFrame, RawLayout, SenderOptions};
use grid_source::{Grid, Ticks};
use serde_json::json;
use st_api::{Ask, Inputs, Signal, SourceId, StreamerApi};
use st_reel::{Message, hear};
use st_send::Packet;
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout};
use wstack_state::{Link, Outcome};

const SOON: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

struct Engine(Child);

/// So that nothing is left of a test that fails.
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sends a grey picture in full size to `target` until `ends`.
fn strih(target: String, ends: &AtomicBool) {
    let grid = Grid::new(NonZeroU32::new(30).unwrap());
    let opts = SenderOptions::new(BppMode::Fixed(4), None);
    let link = LinkConfig { target, camera_id: 100, cores: Vec::new(), opts, egress_mark: false };
    let sender = JxsSender::start_link(link).unwrap();
    let mut ticks = Ticks::new(grid);
    let (y, c) = (vec![120; 1920 * 1080], vec![128; 960 * 1080]);
    while !ends.load(Ordering::Relaxed) {
        sender.offer_raw(&RawFrame {
            layout: RawLayout::I422,
            width: 1920,
            height: 1080,
            planes: [&y, &c, &c],
            strides: [1920, 960, 960],
            timecode_100ns: grid.start_of(ticks.wait().slot) as i64,
            emit_fps: 30,
        });
    }
}

#[tokio::test]
async fn it_runs_until_it_is_asked_to_end() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("engine.sock");
    let listen = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_streamer-engine"));
    command.arg("--out").arg(folder.path().join("out.sock"));
    command.arg("--link").arg(&socket).arg("--keep").arg(folder.path());
    command.args(["--box", "test", "--strih", "strih-test", "--listen", &listen]);
    command.args(["--hold-ms", "60", "--latency-ms", "600", "--sound-ms", "147"]);
    command.args(["--dante", "no-such-net", "--dante-name", "streamer-test"]);
    let systemd = UnixDatagram::bind(folder.path().join("systemd.sock")).unwrap();
    command.env("NOTIFY_SOCKET", folder.path().join("systemd.sock"));
    let began = Instant::now();
    let mut engine = Engine(command.spawn().unwrap());
    let ends = Arc::new(AtomicBool::new(false));
    let sender = thread::spawn({
        let ends = Arc::clone(&ends);
        move || strih(listen, &ends)
    });

    let link = Link::<StreamerApi>::to(socket);
    let shows = async {
        loop {
            let inputs = link.ask::<Inputs>(Ask::Inputs).await.ok();
            match inputs.and_then(|inputs| inputs.picture) {
                Some(picture) if picture.shown >= 60 => break picture,
                _ => sleep(POLL).await,
            }
        }
    };
    let picture = timeout(SOON, shows).await.expect("it shows nothing");
    let right = ("strih-test", Signal::Ok);
    assert_eq!((picture.from.as_str(), picture.signal), right, "{picture:?}");
    let to_test = json!({"name": "program", "args": {"source": "test", "kind": "fade"}});
    let done = link.command_of(Some("page".into()), serde_json::from_value(to_test).unwrap()).await;
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let state = link.watch().await.unwrap().state;
    assert_eq!((state.program, state.box_name.as_str()), (SourceId::Test, "test"));

    let record = serde_json::from_value(json!({"name": "recording", "args": {"on": true}})).unwrap();
    let done = link.command_of(Some("page".into()), record).await;
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    let first = async {
        let mut out = UnixStream::connect(folder.path().join("out.sock")).await.unwrap();
        let begin = hear(&mut out).await.unwrap().unwrap();
        // The sound of the first picture can come before it.
        while let Some(message) = hear(&mut out).await.unwrap() {
            if let Message::Packet(Packet::Picture(picture)) = message {
                return (begin, picture);
            }
        }
        panic!("it hung up");
    };
    let (begin, picture) = timeout(SOON, first).await.expect("nothing to record");
    assert!(matches!(&begin, Message::Begin { config, .. } if !config.is_empty()), "{begin:?}");
    assert!(picture.is_key && picture.data.len() > 1000, "{} bytes", picture.data.len());

    assert_eq!(engine.0.try_wait().unwrap(), None);
    let asked = Command::new("kill").arg(engine.0.id().to_string()).status().unwrap();
    assert!(asked.success() && engine.0.wait().unwrap().success());
    let seconds = began.elapsed().as_secs_f64().ceil() as usize;
    systemd.set_nonblocking(true).unwrap();
    let mut word = [0; 64];
    let words = std::iter::from_fn(|| systemd.recv(&mut word).ok().map(|n| word[..n].to_vec()));
    let words: Vec<_> = words.map(|word| String::from_utf8(word).unwrap().trim().to_owned()).collect();
    assert_eq!(words[0], "READY=1");
    assert!(words[1..].iter().all(|word| word == "WATCHDOG=1"), "{words:?}");
    assert!((2..=seconds).contains(&words.len()), "{} words in {seconds} s", words.len());
    ends.store(true, Ordering::Relaxed);
    sender.join().unwrap();
}
