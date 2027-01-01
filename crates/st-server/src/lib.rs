//! The door to streamer for everybody else: HTTP, WebSocket and the description of both. It owns nothing of the
//! state and passes everything on to whoever owns it: the engine in another process, or the simulator in the same.

mod commands;
mod counts;
mod ears;
mod eyes;
mod https;
mod ndi;
mod page;
mod pulse;
mod returns;
mod rig;
mod run;

use aide::openapi::Info;
use axum::Router;
use st_api::StreamerApi;
use wstack_state::{Door, Link};

use counts::Counts;

pub use ears::Ears;
pub use eyes::Eyes;
pub use https::{Secure, Site};
pub use ndi::Ndi;
pub use pulse::Pulse;
pub use returns::Returns;
pub use rig::Identity;
pub use run::{run, serve};

/// The names that only we give out, beside those of the house's network.
const DOMAINS: &[&str] = &["newlevel.media"];

const ABOUT: &str = "What goes out to the viewers: PRE, PRO, POST, the broadcast and the recording. \
    The rules in words are in docs/API.md of streamer.";

/// The ways to the engine and to what works beside it.
pub struct Engine {
    pub link: Link<StreamerApi>,
    pub ears: Ears,
    pub eyes: Eyes,
    /// None when the engine says itself how NDI goes, as the simulator does.
    pub ndi: Option<Ndi>,
    /// The output as it comes back.
    pub returns: Returns,
    pub pulse: Pulse,
}

/// Everything that streamer answers, with the page when the program has it. `beside` is what else is there. Has to be
/// called inside of tokio.
pub fn router(version: &str, identity: Identity, engine: Engine, beside: Router) -> Router {
    let Engine { link, ears, eyes, ndi, returns, pulse } = engine;
    let ears = ears.routes(&returns);
    let counts = Counts { link: link.clone(), ndi, returns, pulse };
    let beside = beside.merge(rig::routes(version, identity, counts.clone())).merge(page::routes());
    let door = Door::new(link).domains(DOMAINS);
    let about = Info {
        title: "streamer".into(),
        version: version.into(),
        description: Some(ABOUT.into()),
        ..Info::default()
    };
    let own = commands::routes().with_state(door.clone()).merge(counts.routes());
    let own = own.merge(ears).merge(eyes.routes());
    door.router(about, own, beside)
}
