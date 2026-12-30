use std::io::IsTerminal;

use clap::Parser;
use tracing_subscriber::EnvFilter;
use wstack_tray::Application;

/// The icon of streamer in the bar: how it is, and a way to its page.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The host and the port of streamer.
    #[arg(long, default_value = "127.0.0.1:8785")]
    server: String,
    /// The address of the page that is opened and copied, for other computers too. Without it, the one of the server.
    #[arg(long)]
    url: Option<String>,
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
    let icon = Application {
        name: "streamer",
        program: env!("CARGO_BIN_NAME"),
        server: &args.server,
        page: args.url.as_deref(),
        picture: st_tray::pixel,
    };
    // An icon that is there already is an error: systemd tries again, until the other one is gone.
    Ok(icon.run()?)
}
