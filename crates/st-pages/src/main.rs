use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{ExitCode, exit};
use std::thread;

use anyhow::Context;
use clap::Parser;
use st_beside::pages::Page;
use st_pages::{HEIGHT, News, WIDTH, part, run};
use st_picture::Size;
use tokio::runtime;
use tokio::time::Instant;
use tracing::error;
use tracing_subscriber::EnvFilter;
use web_chromium::{Setup, Wishes};
use web_source::{Shot, Wall, Wanted};

/// Draws and plays the web pages of PRE and POST for the engine.
#[derive(Parser)]
#[command(name = env!("CARGO_BIN_NAME"), version)]
struct Args {
    /// The unix socket of the engine that takes them and says their addresses.
    socket: PathBuf,
    /// The folder for what the pages store.
    #[arg(long)]
    store: PathBuf,
}

/// The pages by the names that Chromium's side knows them by.
const PAGES: [(&str, Page); 2] = [("pre", Page::Pre), ("post", Page::Post)];

fn page(name: &str) -> Option<Page> {
    PAGES.iter().find(|(its, _)| *its == name).map(|(_, page)| *page)
}

struct Screen(News);

impl Wall for Screen {
    fn show(&mut self, name: &str, _: &str, picture: &Shot, grid_ns: i64) -> anyhow::Result<()> {
        let page = page(name).context("nobody asked for this page")?;
        let Shot::Memory { size, bgra } = picture else { anyhow::bail!("it is on a card") };
        let bgra = part(bgra, size.width as usize).with_context(|| format!("it is only {size}"))?;
        Ok(self.0.draw(page, grid_ns, Size::new(WIDTH, HEIGHT)?, &bgra, Instant::now())?)
    }

    fn keep_only(&mut self, _: &dyn Fn(&str) -> bool) {}
}

fn main() -> ExitCode {
    // Chromium starts this program again for its other processes.
    if let Some(code) = web_chromium::helper() {
        return code;
    }
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stdout().is_terminal())
        // It would panic when nobody takes the log any more.
        .log_internal_errors(false)
        .init();
    let Err(why) = draw(Args::parse());
    error!("{why:#}");
    // Without a word to the libraries: what they still do ends with the process.
    exit(1)
}

fn draw(args: Args) -> anyhow::Result<Infallible> {
    let news = News::default();
    let runtime = runtime::Builder::new_current_thread().enable_all().build()?;
    let told = news.clone();
    let wishes = Wishes::default();
    let (wished, mut reloads) = (wishes.clone(), [0; 2]);
    let wants = move |addresses: [String; 2], again: [bool; 2]| {
        let mut pages = BTreeMap::new();
        for (n, ((name, _), address)) in PAGES.iter().zip(addresses).enumerate() {
            reloads[n] += u32::from(again[n]);
            if !address.is_empty() {
                pages.insert((*name).to_owned(), Wanted { address, zoom: 100, reloads: reloads[n] });
            }
        }
        wished.set(pages);
    };
    thread::Builder::new().name("engine".into()).spawn(move || {
        // It ends only with a fault of its own, and without it nobody sees the pages.
        let _end = OnDrop(|| exit(1));
        runtime.block_on(run(&args.socket, &told, wants))
    })?;

    let setup = Setup {
        store: args.store,
        files: None,
        on_processor: true,
        size: web_source::Size { width: WIDTH as u32, height: HEIGHT as u32 },
    };
    let heard = news.clone();
    let ear = move |name: &str, at_ns: i64, frames: &[[f32; 2]]| {
        if let Some(page) = page(name) {
            heard.play(page, at_ns, frames);
        }
    };
    web_chromium::run(&setup, &wishes, Screen(news), Some(Box::new(ear)))
}

struct OnDrop<F: FnMut()>(F);

impl<F: FnMut()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        self.0();
    }
}
