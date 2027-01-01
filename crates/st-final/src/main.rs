mod card;

use std::io::IsTerminal;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::abort;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use card::OnCard;
use clap::Parser;
use grid_source::{Grid, Ticks};
use st_api::PROGRAM_RATES;
use st_beside::{back, serve};
use st_final::{Player, Screen, of_engine, of_restreamer};
use tokio::runtime;
use tokio::sync::watch;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use wstack_view::Rates;
use wstack_view::card::{Source, card_share, run};

/// Slots of the grid in a second.
const RATE: u32 = 30;

/// Each slot has its turn. Longer than any pause of a busy computer.
const HANGS: Duration = Duration::from_secs(10);

/// The name of the picture on the card.
const PICTURE: &str = "streamer/final";

/// Takes the broadcast back from restreamer and decodes it, as a viewer does: the picture for the pages in browsers, the
/// sound, and what was wrong with them for the server of streamer. While nothing is broadcast it does so with what the
/// engine encodes. The card has work with the picture only while somebody looks.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The unix socket where the engine gives what it encodes, and says where it goes.
    #[arg(long)]
    written: PathBuf,
    /// The unix socket where `streamer-server` hears what comes back, and how it goes.
    #[arg(long)]
    back: PathBuf,
    /// The unix socket where `streamer-server` takes the picture. The same in fewer bits is beside it.
    #[arg(long)]
    view: PathBuf,
    /// The folder where programs offer their pictures on the card.
    #[arg(long)]
    share: PathBuf,
}

/// Ends the program when nobody says for a while that it goes on. The thread of the page's picture tells systemd that the
/// program lives, and does not know of the others.
fn watched() -> anyhow::Result<Arc<AtomicBool>> {
    let goes_on = Arc::new(AtomicBool::new(true));
    let seen = Arc::clone(&goes_on);
    thread::Builder::new().name("watch".into()).spawn(move || {
        while seen.swap(false, Ordering::AcqRel) {
            thread::sleep(HANGS);
        }
        // The log is not told: it may be what the program waits for.
        abort();
    })?;
    Ok(goes_on)
}

fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stdout().is_terminal())
        // It would panic when nobody takes the log any more.
        .log_internal_errors(false)
        .init();
    let args = Args::parse();
    // A picture that this program is late with would look like one that the broadcast is late with.
    rig_memory::keep();
    let share = card::ShareName::under(&args.share, PICTURE)?;
    // The same for the other library, which takes it from there.
    let shared = card_share::ShareName::under(&args.share, PICTURE)?;

    let runtime = runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
    let inside = runtime.enter();
    let socket = wstack_state::bind(&args.back).context("the socket for the output")?;
    drop(inside);
    let backs = back::backs();
    runtime.spawn(serve(socket, "output", backs.clone()));
    let (tell, news) = mpsc::channel();
    let (asks, asked) = watch::channel(None);
    let engine = runtime.spawn({
        let tell = tell.clone();
        async move { of_engine(&args.written, &asks, &tell).await }
    });
    let restreamer = runtime.spawn(async move { of_restreamer(asked, &tell).await });

    let rates = Rates::new(PROGRAM_RATES.0, &PROGRAM_RATES.1);
    let source = Source { rates, ..Source::new(shared, args.view) };
    // It also tells systemd that the program lives.
    thread::Builder::new().name("view".into()).spawn(move || {
        let Err(e) = run(&source);
        error!("the output is not encoded for the page any more: {e}");
        abort();
    })?;
    let screen = Screen::start(move || OnCard::open(&share))?;

    let grid = Grid::new(NonZeroU32::new(RATE).context("no rate")?);
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let mut player = Player::new(since.as_millis() as u64, screen);
    let mut ticks = Ticks::new(grid);
    let goes_on = watched()?;
    info!("the output is watched");
    while player.is_well() && !engine.is_finished() && !restreamer.is_finished() {
        let tick = ticks.wait();
        player.hear(tick.missed, news.try_iter());
        for missed in (0..=tick.missed).rev() {
            let back = player.turn(grid.start_ns(tick.slot.back(missed)));
            // Nobody listens when no server is there.
            let _ = backs.send(Arc::new(back));
        }
        goes_on.store(true, Ordering::Release);
    }
    // Without the usual end, also of the libraries: letting go of a card that hangs can take for ever. systemd starts it
    // again.
    error!("the output is not watched any more");
    abort();
}
