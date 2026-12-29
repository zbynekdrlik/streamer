use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;
use st_core::Setup;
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
    /// How long a fade takes when the command does not say it, in ms.
    #[arg(long, default_value_t = 2000)]
    fade_ms: u32,
    /// The file for what is on. Without it a new start begins from the beginning.
    #[arg(long)]
    keep: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_ansi(std::io::stdout().is_terminal()).init();
    let args = Args::parse();
    let version = env!("CARGO_PKG_VERSION");
    let setup = Setup {
        version: version.into(),
        box_name: args.box_name,
        fade_ms: args.fade_ms,
        people: args.people,
    };
    let simulator = st_sim::start(setup, args.keep)?;
    let router = st_server::router(version, simulator.link, st_sim::control(simulator.pretend));
    st_server::run(args.listen, router).await?;
    Ok(())
}
