use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use axum::{Extension, Router};
use clap::Parser;
use st_server::{Ears, Engine, Eyes, Identity, Ndi, Pulse, Returns, Secure, Site};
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
    /// The socket where `streamer-ndi` says how the broadcast in the network goes. It need not be there yet.
    #[arg(long)]
    ndi: Option<PathBuf>,
    /// The socket where `streamer-final` gives the output as it comes back: how it goes, and its sound. It need not be
    /// there yet.
    #[arg(long)]
    back: PathBuf,
    /// The socket where `streamer-view` gives the live picture of the preview and the sources for the page. It need not be
    /// there yet. Without this the page has none.
    #[arg(long)]
    view: Option<PathBuf>,
    /// The same of `streamer-final`, with the picture of the output.
    #[arg(long)]
    program_view: Option<PathBuf>,
    /// The file that says which computer of the rig this is.
    #[arg(long, default_value = "/etc/mediabox/machine.json")]
    machine: PathBuf,
    /// Where dsync says whether the clock of this computer goes with the one that all of the rig go by.
    #[arg(long, default_value = "127.0.0.1:8898")]
    clock: SocketAddr,
    /// The public name of the page. It is served there over HTTPS too: a browser on another computer plays the live
    /// picture and the sound only then. Without a name behind it the page is served as without this, and that is told.
    #[arg(long, requires_all = ["token", "certificate"], num_args = 0..=1, default_missing_value = "")]
    site: Option<String>,
    /// The address to listen at for the public name.
    #[arg(long, default_value = "0.0.0.0:443")]
    secure: SocketAddr,
    /// The file with the token of Cloudflare, with which the certificate for the public name is got.
    #[arg(long)]
    token: Option<PathBuf>,
    /// The folder where that certificate is kept.
    #[arg(long)]
    certificate: Option<PathBuf>,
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
        let engine = Engine {
            link: Link::to(args.link),
            ears: Ears::to(args.sounds),
            eyes: Eyes::to(args.view.as_deref(), args.program_view.as_deref()),
            ndi: args.ndi.map(Ndi::to),
            returns: Returns::to(args.back),
            pulse: Pulse::here(args.clock),
        };
        let router = st_server::router(env!("CARGO_PKG_VERSION"), identity, engine, Router::new());
        let site = args.site.zip(args.token).zip(args.certificate);
        let Some(((name, token), certificate)) = site else {
            return st_server::run(args.listen, router).await;
        };
        let secure = Secure::default();
        let router = router.layer(Extension(secure.clone()));
        let site = Site { name, address: args.secure, token, certificate };
        tokio::select! {
            // The address of the Stream Deck comes first.
            biased;
            ended = st_server::run(args.listen, router.clone()) => ended,
            never = secure.serve(site, router) => match never {},
        }
    })?;
    Ok(())
}
