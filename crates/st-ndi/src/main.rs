use std::collections::BTreeMap;
use std::fs;
use std::io::IsTerminal;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use av_ndi::start_mark;
use clap::Parser;
use ndi_output::{Grid, How, Ndi, Outputs, Wanted};
use st_beside::ndi::{Goes, news};
use st_beside::{Life, Live, serve};
use st_ndi::Broadcast;
use tokio::runtime;
use tokio::signal::unix::{SignalKind, signal};
use tracing::warn;
use tracing_subscriber::EnvFilter;

/// The only output, by its name here.
const OUTPUT: &str = "broadcast";
/// So often it is looked how it goes.
const TURN: Duration = Duration::from_secs(1);
/// So long the end waits for the network.
const PATIENCE: Duration = Duration::from_secs(3);

/// Sends what goes out over NDI, with nstack: for the strih's multiview and for whoever listens to the broadcast.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The unix socket where the engine gives its pictures.
    #[arg(long)]
    sights: PathBuf,
    /// The unix socket where the engine gives its sound.
    #[arg(long)]
    sounds: PathBuf,
    /// Its name in the network, after the name of the computer.
    #[arg(long, default_value = "stream")]
    name: String,
    /// The unix socket where `streamer-server` hears how it goes.
    #[arg(long)]
    news: PathBuf,
    /// It is there while nstack does something for the first time. When that ends the program, it is not tried again
    /// before a minute is over.
    #[arg(long)]
    mark: PathBuf,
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
    rig_memory::keep();
    let runtime = runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
    // Before nstack is opened, which would else see to that itself.
    let end = runtime.block_on(async { end() })?;
    let news = news();
    let inside = runtime.enter();
    let socket = wstack_state::bind(&args.news).context("the socket for the news")?;
    runtime.spawn(serve(socket, "news of NDI", news.clone()));
    drop(inside);
    let rate = NonZeroU32::new(30).context("no rate")?;
    let broadcast = Broadcast {
        grid: Grid::new(rate),
        sights: args.sights,
        sounds: args.sounds,
        runtime: runtime.handle().clone(),
    };
    let ndi = Arc::new(Ndi::only_nstack(args.mark));
    // The first port of NDI is its: receivers remember it.
    let mut outputs = Outputs::new(Arc::new(broadcast), Arc::clone(&ndi) as _, rate, &[OUTPUT]);
    let ended = send(&mut outputs, args.name, &news, &end);
    outputs.end(Instant::now() + PATIENCE);
    ended
}

/// Until somebody ends it, or until it cannot go on.
fn send(outputs: &mut Outputs, name: String, news: &Live<Goes>, end: &Receiver<()>) -> anyhow::Result<()> {
    let known = known(&name);
    let wanted = Wanted { name, show: String::new(), on: true, may_be_dark: false };
    let wanted = BTreeMap::from([(OUTPUT.to_owned(), wanted)]);
    outputs.follow(&wanted);
    let mut life = Life::begins();
    while end.recv_timeout(TURN) == Err(RecvTimeoutError::Timeout) {
        for told in outputs.report().into_values() {
            let trouble = match told.how {
                How::Well => None,
                How::Lost(why) => Some(why),
                How::Still => bail!("NDI does not come back"),
            };
            // Nobody listens when no server is there.
            let _ = news.send(Arc::new(Goes { name: known.clone(), receivers: told.receivers, trouble }));
        }
        outputs.follow(&wanted);
        life.goes_on();
    }
    Ok(())
}

/// The name under which others in the network know it. NDI puts that of the computer before it.
fn known(name: &str) -> String {
    match fs::read_to_string("/proc/sys/kernel/hostname") {
        Ok(computer) => format!("{} ({name})", computer.trim().to_uppercase()),
        Err(e) => {
            warn!("the name of this computer is not known: {e}");
            name.to_owned()
        }
    }
}

/// Says when the process is asked to end.
fn end() -> anyhow::Result<Receiver<()>> {
    let mut asked = [signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?];
    let (to, end) = channel();
    tokio::spawn(async move {
        let [end, interrupt] = &mut asked;
        tokio::select! { _ = end.recv() => {}, _ = interrupt.recv() => {} }
        // This has nothing to do with nstack. When the program ends by itself, because nstack hangs, the mark stays.
        start_mark::take_back();
        let _ = to.send(());
    });
    Ok(end)
}
