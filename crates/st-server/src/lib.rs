//! The door to streamer for everybody else: HTTP, WebSocket and the description of both. It owns nothing of the
//! state and passes everything on to whoever owns it: the engine in another process, or the simulator in the same.

mod commands;
mod ears;
mod eyes;
mod https;
mod page;
mod rig;
mod run;

use aide::openapi::Info;
use axum::Router;
use st_api::StreamerApi;
use wstack_state::{Door, Link};

pub use ears::Ears;
pub use eyes::Eyes;
pub use https::{Secure, Site};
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
}

/// Everything that streamer answers, with the page when the program has it. `beside` is what else is there.
pub fn router(version: &str, identity: Identity, engine: Engine, beside: Router) -> Router {
    let Engine { link, ears, eyes } = engine;
    let beside = beside.merge(rig::routes(version, identity, link.clone())).merge(page::routes());
    let door = Door::new(link).domains(DOMAINS);
    let about = Info {
        title: "streamer".into(),
        version: version.into(),
        description: Some(ABOUT.into()),
        ..Info::default()
    };
    let own = commands::routes().with_state(door.clone()).merge(ears.routes()).merge(eyes.routes());
    door.router(about, own, beside)
}
