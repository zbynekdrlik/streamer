use std::io::IsTerminal;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use dlink::Place;
use grid_source::{Grid, Ticks};
use st_api::{Encoding, PictureEncoding, Settings, SoundEncoding};
use st_beside::reel::Told;
use st_beside::{Life, sight, sound, written};
use st_card::card_compute::Choice;
use st_card::card_share::ShareName;
use st_card::{Both, Encoder, Held, Offer, Shelf};
use st_core::{News, Setup};
use st_desk::{Clock, Desk};
use st_engine::{
    CATCHES_UP, Channel, Dante, Engine, KEY_MS, Keeper, Line, Live, Need, OnCard, Out, Pages, Painter, Strih,
    Timing, Way, device, first_runtime, keeps_free, wants,
};
use st_picture::{Picture, Size};
use st_send::{Queue, Restreamer};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use wstack_state::Link;

/// Slots of the grid in a second.
const RATE: u32 = 30;

/// In each shelf, besides those that wait for their turn: what the encoder, the small picture and the one for the network
/// hold, what is shown, and what comes just now.
const HELD: usize = Encoder::HOLDS + Offer::HOLDS + Painter::<Held>::HOLDS + 4;

/// Of the strih's pictures so many more wait while the engine catches up.
const LATER: usize = CATCHES_UP as usize;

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
    /// The unix socket where `streamer-ndi` sees what goes out.
    #[arg(long)]
    sights: PathBuf,
    /// The unix socket where `streamer-final` takes what is encoded, as it goes out.
    #[arg(long)]
    written: PathBuf,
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
    /// How long a fade takes in ms. Like the five others that can be set on the page, it holds until somebody does that:
    /// `--pre`, `--post`, `--tail-ms`, `--keep-free-gb` and `--sound-ms`.
    #[arg(long, default_value_t = 2000)]
    fade_ms: u32,
    /// The address of the page that is PRE.
    #[arg(long, default_value_t)]
    pre: String,
    /// The address of the page that is POST.
    #[arg(long, default_value_t)]
    post: String,
    /// How long after the cut to POST and after the end of the broadcast the recording goes on, in ms.
    #[arg(long, default_value_t = 30_000)]
    tail_ms: u32,
    /// So many GB of the disk stay free of recordings.
    #[arg(long, default_value_t = 5)]
    keep_free_gb: u32,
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
    /// How long after it was heard the sound goes out, in ms, from 65 on.
    #[arg(long)]
    sound_ms: u32,
    /// The network card of Dante.
    #[arg(long)]
    dante: String,
    /// The name of the Dante device.
    #[arg(long)]
    dante_name: String,
    /// What the Dante device hears, left and right, each as `CHANNEL@DEVICE`. What Dante Controller sets is kept and
    /// counts more.
    #[arg(long, num_args = 2, value_names = ["LEFT", "RIGHT"])]
    hears: Vec<Channel>,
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
    rig_memory::keep();
    let clock = Clock::start();
    // Before the card and every library that begins threads: they get the priority from here.
    let runtime = first_runtime().context("tokio does not start")?;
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
    let rooms = waiting + LATER + HELD;
    let mut keeper = Keeper::new(both.card(), size, rooms, grid, args.latency_ms, need.clone())?;
    let strih = Strih::start(line, grid, move |arrived| keeper.keep(arrived))?;
    let setup = Setup {
        version: env!("CARGO_PKG_VERSION").into(),
        box_name: args.box_name,
        settings: Settings {
            fade_ms: args.fade_ms,
            pre: args.pre,
            post: args.post,
            tail_ms: args.tail_ms,
            keep_free_gb: args.keep_free_gb,
            sound_ms: args.sound_ms,
        },
        people: args.people,
    };
    let dante_file = args.keep.join("dante.toml");
    let mut desk =
        Desk::open(setup, Some(args.keep), clock.now()).context("the settings and their folder")?;
    let timing = Timing { picture_ms: args.latency_ms, sound_ms: desk.settings().sound_ms };
    let device = device(args.dante_name, dante_file, args.dante_rate, &args.hears);
    let dante = Dante::start(device, Place::Iface(args.dante), timing).context("the Dante device")?;
    let pages = Pages::new(args.latency_ms);
    let live = Live::new(strih, need, dante, pages.clone(), clock.now().wall_ms);

    desk.hear(News::GoesTo(args.restreamer.address().into()), clock.now());
    let (link, requests) = Link::new();
    let inside = runtime.enter();
    let socket = wstack_state::bind(&args.link).context("the socket")?;
    runtime.spawn(wstack_state::serve_socket(socket, link));
    let reel_socket = wstack_state::bind(&args.out).context("the socket for a recording")?;
    let page_socket = wstack_state::bind(&args.pages).context("the socket for the pages")?;
    let sound_socket = wstack_state::bind(&args.sounds).context("the socket for the sound")?;
    let sounds = sound::sounds();
    runtime.spawn(st_beside::serve(sound_socket, "sound", sounds.clone()));
    let sight_socket = wstack_state::bind(&args.sights).context("the socket for the picture")?;
    let sights = sight::sights();
    runtime.spawn(st_beside::serve(sight_socket, "picture", sights.clone()));
    let written_socket = wstack_state::bind(&args.written).context("the socket for what is encoded")?;
    let writings = written::writings();
    runtime.spawn(st_beside::serve(written_socket, "broadcast", writings.clone()));
    let (pages_want, page_wants) = watch::channel(wants(&desk));
    runtime.spawn(st_beside::pages::serve(page_socket, page_wants, move |message| {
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
    let (free, stays_free) = watch::channel(keeps_free(&desk));
    let late = u64::from(args.latency_ms) * u64::from(RATE) / 1000;
    let twice = |side: usize| 2 * side as u32;
    let (width, height) = (twice(size.width()), twice(size.height()));
    let encoding = Encoding {
        picture: PictureEncoding {
            codec: "H.264 High".into(),
            by: both.card().name().into(),
            width,
            height,
            per_second: 30,
            kbit: args.picture_bits / 1000,
            key_ms: KEY_MS,
        },
        sound: SoundEncoding {
            codec: "AAC-LC".into(),
            kbit: args.sound_bits / 1000,
            hz: 48_000,
            channels: 2,
        },
    };
    let out = Out {
        air,
        reel,
        room: room_told,
        finished,
        free,
        pages: pages_want,
        sounds,
        writings,
        to: args.restreamer.to_string().into(),
        late,
        size: (width, height),
        bits: args.picture_bits + args.sound_bits,
        encoding,
    };
    let (air_queue, reel_queue) = (Arc::clone(&out.air.queue), Arc::clone(&out.reel.queue));
    let page = args.share.and_then(|folder| {
        let offer = ShareName::under(folder, PAGE).map_err(anyhow::Error::from);
        let offer = offer.and_then(|name| Ok(both.offer(size, &name, None)?));
        offer.inspect_err(|e| error!("the page has no picture: {e:#}")).ok()
    });
    let maker = OnCard::new(&both, size, args.picture_bits, out.packets(), page, Some(sights))?;
    let mut ticks = Ticks::delayed(grid, Duration::from_millis(args.latency_ms.into()));
    let mut tick = ticks.wait();
    let mut engine = Engine::new(desk, requests, live, maker, args.sound_bits, tick.slot.0 as i64, out)?;
    let config = engine.config().to_vec();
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
            Told::Room(now) => drop(room.send(now)),
            Told::Finished(path) => drop(complete.send(Some(path))),
        };
        st_beside::reel::offer(reel_socket, &config, &reel_queue, reel_wanted, stays_free, tell).await;
    });
    let mut life = Life::begins();
    info!("the engine runs");
    while !ends.load(Ordering::Relaxed) {
        match engine.beat(tick, clock.now()) {
            Ok(0) if tick.missed > 0 => info!("{} pictures were made after their time", tick.missed),
            Ok(0) => {}
            Ok(left_out) => warn!("{left_out} pictures were left out, there was no time for them"),
            Err(e) => {
                error!("{e:#}");
                // Without the usual end: letting go of a card that hangs can take for ever. systemd starts it again.
                std::process::exit(1);
            }
        }
        if sender.is_finished() {
            error!("nobody sends the broadcast any more");
            std::process::exit(1);
        }
        life.goes_on();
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
