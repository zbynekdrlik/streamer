//! The program with the real Chromium, and the engine's real side of the socket.

use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use st_beside::pages::{Message, Page, Wants, serve};
use tempfile::TempDir;
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::watch;
use tokio::time::timeout;

/// Each second it is white for a tenth of one, and one can hear it.
const FLASHES: &str = "<body style='margin:0;background:black'><script>
    const all = new AudioContext(), tone = all.createConstantSource();
    tone.offset.value = 0; tone.connect(all.destination); tone.start();
    let next = 1;
    (function draw() {
        if (all.currentTime > next - 0.2) {
            tone.offset.setValueAtTime(0.5, next); tone.offset.setValueAtTime(0, next + 0.1); next += 1;
        }
        const heard = all.getOutputTimestamp().contextTime;
        document.body.style.background = heard > 0.9 && heard % 1 < 0.1 ? 'white' : 'black';
        requestAnimationFrame(draw);
    })()</script>";

/// It stands still.
const GREY: &str = "<body style='margin:0;background:#808080'>";
const WHITE: &str = "<body style='margin:0;background:white'>";

/// Chromium takes its time on a loaded computer.
const SOON: Duration = Duration::from_secs(60);

/// The program, which ends with this.
struct Program(Child);

impl Program {
    fn start(socket: &Path, store: &Path) -> Self {
        let mut program = match std::env::var_os("STREAMER_PAGES") {
            Some(of_archive) => {
                let mut program = Command::new(of_archive);
                // With it, which is cargo's, it would take the Chromium of the build and not the one beside it.
                program.env_remove("LD_LIBRARY_PATH");
                program
            }
            None => Command::new(env!("CARGO_BIN_EXE_streamer-pages")),
        };
        program.arg(socket).arg("--store").arg(store);
        Self(program.spawn().unwrap())
    }

    /// Ends the processes of Chromium that draw pages, as if they had crashed.
    fn crash_the_pages(&self) {
        // They come from the one that waits to become one of them.
        let wait = ["-P", &self.0.id().to_string(), "-f", "--", "--type=zygote --no-sandbox"];
        let found = Command::new("pgrep").args(wait).output().unwrap();
        let waits = String::from_utf8(found.stdout).unwrap();
        assert!(Command::new("pkill").args(["-9", "-P", waits.trim()]).status().unwrap().success());
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Engine(UnboundedReceiver<Option<Message>>);

impl Engine {
    async fn next(&mut self) -> Message {
        let next = timeout(SOON, self.0.recv()).await;
        next.expect("nothing is said").unwrap().expect("the program is gone")
    }

    async fn hears_that(&mut self, wanted: [bool; 2]) {
        let hears = async { while self.next().await != (Message::Lives { works: wanted }) {} };
        timeout(SOON, hears).await.unwrap_or_else(|_| panic!("it does not say {wanted:?}"));
    }

    /// Until POST is as bright as this.
    async fn sees(&mut self, wanted: u8) {
        let sees = async {
            loop {
                if let Message::Picture { page: Page::Post, planes, .. } = self.next().await
                    && middle(&planes) == wanted
                {
                    break;
                }
            }
        };
        timeout(SOON, sees).await.unwrap_or_else(|_| panic!("POST does not become {wanted}"));
    }
}

/// The brightness in the middle.
fn middle(planes: &[u8]) -> u8 {
    assert_eq!(planes.len(), 2 * 1920 * 1080);
    planes[540 * 1920 + 960]
}

#[tokio::test(flavor = "multi_thread")]
async fn both_pages_are_seen_and_heard_and_come_again_after_a_crash_or_with_another_address() {
    let is_broken = Arc::new(AtomicBool::new(false));
    // How often PRE and POST were asked for.
    let asked = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
    let page = |n: usize, html: &'static str| {
        let (is_broken, asked) = (Arc::clone(&is_broken), Arc::clone(&asked));
        get(async move || {
            asked[n].fetch_add(1, Ordering::Relaxed);
            match is_broken.load(Ordering::Relaxed) {
                true => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                false => Html(html).into_response(),
            }
        })
    };
    let site = Router::new().route("/flashes", page(0, FLASHES));
    let site = site.route("/grey", page(1, GREY)).route("/white", page(1, WHITE));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await });

    let folder = TempDir::new().unwrap();
    let path = folder.path().join("pages.sock");
    let (tell, heard) = unbounded_channel();
    let socket = UnixListener::bind(&path).unwrap();
    let pages = |post: &str, reloads| Wants {
        addresses: [format!("{server}/flashes"), format!("{server}/{post}")],
        reloads,
    };
    let (wants, wanted) = watch::channel(pages("grey", [0, 0]));
    tokio::spawn(serve(socket, wanted, move |message| drop(tell.send(message))));
    let mut engine = Engine(heard);
    let program = Program::start(&path, &folder.path().join("store"));

    // Four flashes, and where their sound begins. What belongs together comes at nearly the same time, in any order.
    let (mut flashes, mut tones) = (Vec::new(), Vec::new());
    let (mut was_white, mut was_loud, mut greys) = (true, true, Vec::new());
    let began = Instant::now();
    while flashes.len() < 5 || tones.len() < 5 {
        assert!(began.elapsed() < SOON, "flashes at {flashes:?}, tones at {tones:?}, greys {greys:?}");
        match engine.next().await {
            Message::Picture { page: Page::Pre, at_ns, planes } => {
                let is_white = middle(&planes) == 235;
                assert!(is_white || middle(&planes) == 16);
                if is_white && !was_white {
                    flashes.push(at_ns);
                }
                was_white = is_white;
            }
            Message::Picture { page: Page::Post, planes, .. } => greys.push(middle(&planes)),
            Message::Sound { page: Page::Pre, at_ns, frames } => {
                for (n, [left, right]) in frames.into_iter().enumerate() {
                    assert_eq!(left, right);
                    let is_loud = left > 0.25;
                    if is_loud && !was_loud {
                        tones.push(at_ns + n as i64 * 1_000_000_000 / 48_000);
                    }
                    was_loud = is_loud;
                }
            }
            Message::Sound { page: Page::Post, frames, .. } => {
                let loudest = frames.as_flattened().iter().fold(0_f32, |most, it| most.max(it.abs()));
                // `web-chromium` takes a hum of -66 dB away that keeps the sound open, at the very start also before it is there.
                assert!(loudest < 0.001, "it plays nothing, and one hears {loudest}");
            }
            Message::Lives { .. } => {}
        }
    }
    // A single one can come late on a loaded computer.
    let off_ms = |flash: &i64| {
        tones.iter().map(|tone| (tone - flash) / 1_000_000).min_by_key(|off| off.abs()).unwrap()
    };
    let mut all: Vec<_> = flashes[..5].iter().map(off_ms).collect();
    println!("the tones are {all:?} ms after their flashes");
    all.sort_unstable();
    assert!(all[2].abs() <= 60, "{all:?} ms");
    // The first one can come before Chromium has drawn anything.
    assert!(matches!(greys[..], [126] | [16, 126]), "a page that stands still is said once: {greys:?}");
    engine.hears_that([true, true]).await;

    is_broken.store(true, Ordering::Relaxed);
    program.crash_the_pages();
    engine.hears_that([false, false]).await;
    is_broken.store(false, Ordering::Relaxed);
    engine.hears_that([true, true]).await;

    // Another address, and the same one anew: PRE goes on meanwhile.
    let times = || [0, 1].map(|n: usize| asked[n].load(Ordering::Relaxed));
    let [pre, post] = times();
    wants.send(pages("white", [0, 0])).unwrap();
    engine.sees(235).await;
    assert_eq!(times(), [pre, post + 1]);
    wants.send(pages("white", [0, 1])).unwrap();
    let again = async {
        while times() != [pre, post + 2] {
            engine.next().await;
        }
    };
    timeout(SOON, again).await.expect("it is not loaded anew");
    engine.hears_that([true, true]).await;
    // Without an address there is no page.
    wants
        .send(Wants { addresses: [pages("", [0, 1]).addresses[0].clone(), String::new()], reloads: [0, 1] })
        .unwrap();
    engine.hears_that([true, false]).await;
}
