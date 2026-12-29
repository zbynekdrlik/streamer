use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use axum::Router;
use clap::Parser;
use st_server::{Ears, Engine, Eyes, Identity};
use tokio::runtime::Runtime;
use tracing_subscriber::EnvFilter;
use wstack_state::Link;

/// The API of streamer. The engine makes the picture in a process of its own, so a new start of either does not stop
/// the other.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The address to listen at.
    #[arg(long, default_value = "0.0.0.0:8785")]
    listen: SocketAddr,
    /// The socket of the engine. It need not be there yet.
    #[arg(long)]
    link: PathBuf,
    /// The socket where the engine gives its sound, for the levels and for listening. It need not be there yet.
    #[arg(long)]
    sounds: PathBuf,
    /// The socket where `streamer-view` gives the live picture for the page. It need not be there yet. Without this the
    /// page has none.
    #[arg(long)]
    view: Option<PathBuf>,
    /// The file that says which computer of the rig this is.
    #[arg(long, default_value = "/etc/mediabox/machine.json")]
    machine: PathBuf,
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
    let runtime = Runtime::new().context("tokio does not start")?;
    runtime.block_on(async {
        let identity = Identity::In(args.machine);
        let eyes = args.view.as_deref().map_or_else(Eyes::shut, Eyes::to);
        let engine = Engine { link: Link::to(args.link), ears: Ears::to(args.sounds), eyes };
        let router = st_server::router(env!("CARGO_PKG_VERSION"), identity, engine, Router::new());
        st_server::run(args.listen, router).await
    })?;
    Ok(())
}
