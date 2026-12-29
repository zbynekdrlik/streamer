use std::io::IsTerminal;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Parser;
use dlink::{Config, Place};
use grid_source::{Grid, Ticks};
use sd_notify::NotifyState;
use st_beside::reel::Told;
use st_beside::sound;
use st_card::card_compute::Choice;
use st_card::card_share::ShareName;
use st_card::{Both, Encoder, Held, Offer, Shelf};
use st_core::{News, Setup};
use st_desk::{Clock, Desk};
use st_engine::{Dante, Engine, Keeper, Line, Live, Need, OnCard, Out, Pages, Strih, Timing, Way, hours};
use st_picture::{Picture, Size};
use st_send::{Queue, Restreamer};
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use wstack_state::Link;

/// Slots of the grid in a second.
const RATE: u32 = 30;

/// In each shelf, besides those that wait for their turn: what the encoder and the small picture hold, what is shown, and what comes
/// just now.
const HELD: usize = Encoder::HOLDS + Offer::HOLDS + 4;

/// The name of the small picture, where `streamer-view` finds it.
const PAGE: &str = "streamer/page";

/// The engine of streamer: takes the program of the strih, and makes and encodes the picture and the sound of the
/// broadcast.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The unix socket where `streamer-server` finds it.
    #[arg(long)]
    link: PathBuf,
    /// The unix socket where `streamer-out` takes a recording and writes it.
    #[arg(long)]
    out: PathBuf,
    /// The unix socket where `streamer-pages` brings PRE and POST.
    #[arg(long)]
    pages: PathBuf,
    /// The unix socket where `streamer-server` hears what goes out and the preview.
    #[arg(long)]
    sounds: PathBuf,
    /// Where the broadcast goes: `rtmp://127.0.0.1:1234/live/KEY`, with the name of the broadcast in restreamer.
    #[arg(long)]
    restreamer: Restreamer,
    /// The name of this computer.
    #[arg(long = "box")]
    box_name: String,
    /// The folder for what is on, for the settings and for the Dante device.
    #[arg(long)]
    keep: PathBuf,
    /// The names of the clients through which people work. Every other one is a tool.
    #[arg(long, value_delimiter = ',', default_value = "companion,page")]
    people: Vec<String>,
    /// How long a fade takes in ms, until the settings say something else.
    #[arg(long, default_value_t = 2000)]
    fade_ms: u32,
    /// The computer that sends the program, for example `strih-snv`.
    #[arg(long)]
    strih: String,
    /// The address where its JPEG XS comes.
    #[arg(long)]
    listen: SocketAddr,
    /// How long a picture waits for what is sent again, in ms.
    #[arg(long)]
    hold_ms: u32,
    /// How long after it was captured a picture goes out, in ms.
    #[arg(long)]
    latency_ms: u32,
    /// How long after it was heard the sound goes out, in ms, from 55 on.
    #[arg(long)]
    sound_ms: u32,
    /// The network card of Dante.
    #[arg(long)]
    dante: String,
    /// The name of the Dante device. What it hears is set in Dante Controller and kept.
    #[arg(long)]
    dante_name: String,
    /// The rate of the Dante network.
    #[arg(long, default_value_t = 96_000)]
    dante_rate: u32,
    /// The folder where programs offer their pictures on the card. Without it the page has no picture.
    #[arg(long)]
    share: Option<PathBuf>,
    /// Bits a second of the picture.
    #[arg(long, default_value_t = 19_000_000)]
    picture_bits: u32,
    /// Bits a second of the sound.
    #[arg(long, default_value_t = 320_000)]
    sound_bits: u32,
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
    let clock = Clock::start();
    let runtime = Runtime::new().context("tokio does not start")?;
    let ends = runtime.block_on(async { ends() })?;

    let grid = Grid::new(NonZeroU32::new(RATE).context("no rate")?);
    let size = Size::new(1920, 1080)?;
    let both = Both::open(&Choice::Best)?;
    let waiting = (u64::from(args.latency_ms) * u64::from(RATE)).div_ceil(1000) as usize;
    // Of their own, so that no page takes a room of the strih.
    let page_shelf = Shelf::new(both.card(), size, Pages::<Held>::HOLDS + HELD)?;
    let line =
        Line { from: args.strih, listen: args.listen, hold_ms: args.hold_ms, latency_ms: args.latency_ms };
    let need = Need::default();
    let mut keeper = Keeper::new(both.card(), size, waiting + HELD, grid, args.latency_ms, need.clone())?;
    let strih = Strih::start(line, grid, move |arrived| keeper.keep(arrived))?;
    let timing = Timing { picture_ms: args.latency_ms, sound_ms: args.sound_ms };
    let device = Config::new(args.dante_name, args.keep.join("dante.toml"))
        .rx(["Program L", "Program R"])
        .network_rate(args.dante_rate)
        .product("streamer", "streamer");
    let dante = Dante::start(device, Place::Iface(args.dante), timing).context("the Dante device")?;
    let pages = Pages::new(args.latency_ms);
    let live = Live::new(strih, need, dante, pages.clone(), clock.now().wall_ms);

    let setup = Setup {
        version: env!("CARGO_PKG_VERSION").into(),
        box_name: args.box_name,
        fade_ms: args.fade_ms,
        people: args.people,
    };
    let mut desk = Desk::open(setup, Some(args.keep), clock.now()).context("the folder of what is kept")?;
    desk.hear(News::GoesTo(args.restreamer.address().into()), clock.now());
    let (link, requests) = Link::new();
    let inside = runtime.enter();
    let socket = wstack_state::bind(&args.link).context("the socket")?;
    runtime.spawn(wstack_state::serve_socket(socket, link));
    let reel_socket = wstack_state::bind(&args.out).context("the socket for a recording")?;
    let page_socket = wstack_state::bind(&args.pages).context("the socket for the pages")?;
    let sound_socket = wstack_state::bind(&args.sounds).context("the socket for the sound")?;
    let sounds = sound::sounds();
    runtime.spawn(sound::serve(sound_socket, sounds.clone()));
    runtime.spawn(st_beside::pages::serve(page_socket, move |message| {
        pages.hear(message, |planes| {
            let picture = Picture::in_one(size, planes).map_err(|e| e.to_string())?;
            page_shelf.keep(&picture).map_err(|e| e.to_string())
        });
    }));
    drop(inside);

    let (air, (air_wanted, air_tell)) = way();
    let (reel, (reel_wanted, reel_tell)) = way();
    let (room, room_told) = watch::channel(None);
    let (complete, finished) = watch::channel(None);
    let out = Out { air, reel, room: room_told, finished, sounds };
    let [air_queue, reel_queue] = out.queues();
    let page = args.share.and_then(|folder| {
        let offer = ShareName::under(folder, PAGE).map_err(anyhow::Error::from);
        let offer = offer.and_then(|name| Ok(both.offer(size, &name, None)?));
        offer.inspect_err(|e| error!("the page has no picture: {e:#}")).ok()
    });
    let maker = OnCard::new(&both, size, args.picture_bits, out.queues(), page)?;
    let mut ticks = Ticks::delayed(grid, Duration::from_millis(args.latency_ms.into()));
    let mut tick = ticks.wait();
    let mut engine = Engine::new(desk, requests, live, maker, args.sound_bits, tick.slot.0 as i64, out)?;
    let config = engine.config().to_vec();
    let bits = args.picture_bits + args.sound_bits;
    let sender = runtime.spawn({
        let config = config.clone();
        async move {
            let tell = |run, goes_out| {
                air_tell.send_replace(Some((run, goes_out)));
            };
            st_send::broadcast(&args.restreamer, &config, &air_queue, air_wanted, tell).await;
        }
    });
    runtime.spawn(async move {
        // The engine is gone when nobody hears it.
        let tell = |told| match told {
            Told::File(run, file) => drop(reel_tell.send(Some((run, file)))),
            Told::Room(left) => drop(room.send(left.map(|left| hours(left, bits)))),
            Told::Finished(path) => drop(complete.send(Some(path))),
        };
        st_beside::reel::offer(reel_socket, &config, &reel_queue, reel_wanted, tell).await;
    });
    let mut systemd = Systemd::ready();
    info!("the engine runs");
    while !ends.load(Ordering::Relaxed) {
        if tick.missed > 0 {
            warn!("{} pictures were left out, there was no time for them", tick.missed);
        }
        if let Err(e) = engine.beat(tick, clock.now()) {
            error!("{e:#}");
            // Without the usual end: letting go of a card that hangs can take for ever. systemd starts it again.
            std::process::exit(1);
        }
        if sender.is_finished() {
            error!("nobody sends the broadcast any more");
            std::process::exit(1);
        }
        systemd.lives();
        tick = ticks.wait();
    }
    Ok(())
}

/// What is at the other end of a [`Way`]: what is wanted, and where it is said how it stands.
type Beyond<T> = (watch::Receiver<Option<u64>>, watch::Sender<Option<(u64, T)>>);

fn way<T>() -> (Way<T>, Beyond<T>) {
    let ((wanted, wants), (tell, told)) = (watch::channel(None), watch::channel(None));
    (Way { queue: Arc::new(Queue::default()), wanted, told }, (wants, tell))
}

/// Who started the program and ends it when it hangs. Nobody hears this when that was not systemd.
struct Systemd {
    told: Instant,
    is_deaf: bool,
}

impl Systemd {
    fn ready() -> Self {
        let mut it = Self { told: Instant::now(), is_deaf: false };
        it.tell(NotifyState::Ready);
        it
    }

    /// Once a second is enough. Each word waits when systemd does not read them.
    fn lives(&mut self) {
        if self.told.elapsed() >= Duration::from_secs(1) {
            self.tell(NotifyState::Watchdog);
        }
    }

    fn tell(&mut self, word: NotifyState) {
        self.told = Instant::now();
        if let Err(e) = sd_notify::notify(&[word])
            && !std::mem::replace(&mut self.is_deaf, true)
        {
            warn!("systemd does not hear whether the engine lives: {e}");
        }
    }
}

/// It becomes true when the process is asked to end.
fn ends() -> anyhow::Result<Arc<AtomicBool>> {
    let ends = Arc::new(AtomicBool::new(false));
    let mut asked = [signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?];
    tokio::spawn({
        let ends = Arc::clone(&ends);
        async move {
            let [end, interrupt] = &mut asked;
            tokio::select! { _ = end.recv() => {}, _ = interrupt.recv() => {} }
            info!("stopping");
            ends.store(true, Ordering::Relaxed);
        }
    });
    Ok(ends)
}
