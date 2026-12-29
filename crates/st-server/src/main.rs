use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use axum::Router;
use clap::Parser;
use st_server::{Ears, Identity};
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
        let link = Link::to(args.link);
        let identity = Identity::In(args.machine);
        let ears = Ears::to(args.sounds);
        let router = st_server::router(env!("CARGO_PKG_VERSION"), identity, link, ears, Router::new());
        st_server::run(args.listen, router).await
    })?;
    Ok(())
}
