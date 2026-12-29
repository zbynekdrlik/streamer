//! What goes out and the preview, live for the pages in browsers: taken from the graphics card, encoded there and given to
//! the server, which sends it on. It is a program of its own, because the driver of the card can end it, and that must not
//! end the broadcast.

use std::io::IsTerminal;
use std::path::PathBuf;

use clap::Parser;
use st_api::VIEW_RATES;
use tracing_subscriber::EnvFilter;
use wstack_view::Rates;
use wstack_view::card::card_share::ShareName;
use wstack_view::card::{Source, run};

/// Gives the picture of streamer to its server, for the pages in browsers. The card has work with it only while somebody
/// looks.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// Where the server takes it. The same in fewer bits is beside it.
    socket: PathBuf,
    /// The folder where programs offer their pictures on the card, as the engine has it.
    #[arg(long)]
    share: PathBuf,
    /// The picture as the engine offers it.
    #[arg(long, default_value = "streamer/page")]
    picture: String,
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
    let share = ShareName::under(args.share, &args.picture)?;
    let rates = Rates::new(VIEW_RATES.0, &VIEW_RATES.1);
    let Err(error) = run(&Source { rates, ..Source::new(share, args.socket) });
    Err(error.into())
}
