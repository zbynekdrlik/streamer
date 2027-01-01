use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;
use st_api::Settings;
use st_core::Setup;
use st_server::{Ears, Engine, Eyes, Identity, Pulse, Returns};
use tracing_subscriber::EnvFilter;

/// streamer without pictures: its real API and rules, for making clients.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The address to listen at.
    #[arg(long, default_value = "0.0.0.0:8785")]
    listen: SocketAddr,
    /// The name of the computer it pretends to be.
    #[arg(long = "box", default_value = "stream-sim")]
    box_name: String,
    /// The names of the clients through which people work. Every other one is a tool.
    #[arg(long, value_delimiter = ',', default_value = "companion,page")]
    people: Vec<String>,
    /// How long a fade takes in ms, until the settings say something else.
    #[arg(long, default_value_t = 2000)]
    fade_ms: u32,
    /// The address of the page that is PRE, until the settings say another one. Nobody opens it.
    #[arg(long, default_value = "http://presenter.lan/stream/pre")]
    pre: String,
    /// The same for POST.
    #[arg(long, default_value = "http://presenter.lan/stream/post")]
    post: String,
    /// The folder for what is on and for the settings. Without it a new start begins from the beginning.
    #[arg(long)]
    keep: Option<PathBuf>,
    /// The socket where somebody gives a live picture of the preview and the sources for the page. The simulator has none
    /// itself.
    #[arg(long)]
    view: Option<PathBuf>,
    /// The same with the picture of what goes out.
    #[arg(long)]
    program_view: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stdout().is_terminal())
        // It would panic when nobody takes the log any more.
        .log_internal_errors(false)
        .init();
    let args = Args::parse();
    let version = env!("CARGO_PKG_VERSION");
    let identity = Identity::named(&args.box_name);
    let setup = Setup {
        version: version.into(),
        box_name: args.box_name,
        settings: Settings { fade_ms: args.fade_ms, pre: args.pre, post: args.post, ..Settings::default() },
        people: args.people,
    };
    let simulator = st_sim::start(setup, args.keep)?;
    let engine = Engine {
        link: simulator.link,
        ears: Ears::here(simulator.sounds),
        eyes: Eyes::to(args.view.as_deref(), args.program_view.as_deref()),
        ndi: None,
        returns: Returns::here(&simulator.backs),
        pulse: Pulse::pretended(simulator.computer),
    };
    let router =
        st_server::router(version, identity, engine, st_sim::control(simulator.pretend, simulator.pages));
    st_server::run(args.listen, router).await?;
    Ok(())
}
