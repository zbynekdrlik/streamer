use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use recording_file::Folder;
use st_out::{Writer, run};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

/// The size of the broadcast.
const SIZE: (u32, u32) = (3840, 2160);

/// Writes the recording of the engine into files.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The unix socket where the engine gives it away.
    socket: PathBuf,
    /// The folder of the files. It is not made: its disk may be away.
    #[arg(long)]
    folder: PathBuf,
    /// So many GB of the disk stay free.
    #[arg(long, default_value_t = 5)]
    keep_free_gb: u64,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stdout().is_terminal())
        // It would panic when nobody takes the log any more.
        .log_internal_errors(false)
        .init();
    let args = Args::parse();
    rig_memory::keep();
    let kept = args.keep_free_gb.checked_mul(1_000_000_000).context("no disk is so large")?;
    let writer = Writer::new(Folder::new(args.folder), kept, SIZE);
    let mut asked = [signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?];
    let ends = async {
        let [end, interrupt] = &mut asked;
        tokio::select! { _ = end.recv() => {}, _ = interrupt.recv() => {} }
    };
    run(&args.socket, writer, ends).await;
    Ok(())
}
