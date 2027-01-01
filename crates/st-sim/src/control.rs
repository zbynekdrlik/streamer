//! What only the simulator has, apart from streamer's API.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer, Serialize};
use st_api::{Computer, NdiOutput, Signal, SourceId};
use st_beside::back::Counts as Faults;
use st_beside::pages::Wants;
use tokio::sync::{mpsc, watch};

use crate::{Missing, Pretended, Trouble};

type Control = mpsc::Sender<Pretended>;

#[derive(Deserialize)]
struct SignalBody {
    signal: Signal,
}

/// Half a second.
const HALF_PICTURES: u64 = 15;
const HALF_SAMPLES: u64 = 24_000;

/// What is not said stays as it is. A field with a wrong name would do nothing without a word.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MissingBody {
    picture: MissingPictures,
    sound: MissingSound,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MissingPictures {
    lost: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MissingSound {
    lost: u64,
    signal: Option<Signal>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TroubleBody {
    pictures: TroublePictures,
    /// `null` is a `streamer-ndi` that says nothing.
    #[serde(deserialize_with = "said")]
    ndi: Option<Option<NdiOutput>>,
    back: TroubleBack,
}

/// What is wrong with the output that comes back.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct TroubleBack {
    missing: u32,
    late: u32,
    damaged: u32,
    silent_ms: u32,
    unseen: u32,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct TroublePictures {
    late: u64,
    left_out: u64,
}

/// What stands there, also `null`.
fn said<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(from).map(Some)
}

#[derive(Deserialize)]
struct WorksBody {
    works: bool,
}

#[derive(Deserialize)]
struct RoomBody {
    hours: u32,
}

/// The page of a source, as `streamer-pages` would draw it.
#[derive(Serialize)]
struct Page {
    address: String,
    /// How many times it was loaded anew.
    reloads: u32,
}

/// `pages` has those that would be drawn.
pub fn router(control: Control, pages: watch::Receiver<Wants>) -> Router {
    let signal = async |State(control): State<Control>, Path(source), Json(body): Json<SignalBody>| {
        // One that is not known here would be forgotten without a word.
        if source == SourceId::Unknown || body.signal == Signal::Unknown {
            return StatusCode::BAD_REQUEST;
        }
        pretend(&control, Pretended::Signal(source, body.signal)).await
    };
    let inputs = async |State(control): State<Control>, Json(body): Json<MissingBody>| {
        let MissingBody { picture, sound } = body;
        // Sound has no place of its own, so it cannot come late for it.
        if matches!(sound.signal, Some(Signal::Unknown | Signal::Late)) {
            return StatusCode::BAD_REQUEST;
        }
        // After half a second without a picture the signal is `lost`, and that is said to the address of the source.
        if picture.lost >= HALF_PICTURES || sound.lost >= HALF_SAMPLES {
            return StatusCode::BAD_REQUEST;
        }
        let missing = Missing { pictures: picture.lost, samples: sound.lost, sound: sound.signal };
        pretend(&control, Pretended::Missing(missing)).await
    };
    let outputs = async |State(control): State<Control>, Json(body): Json<TroubleBody>| {
        let TroubleBody { pictures: TroublePictures { late, left_out }, ndi, back } = body;
        let back = Faults {
            pictures: 0,
            missing: back.missing.into(),
            late: back.late.into(),
            damaged: back.damaged.into(),
            silent: 48 * u64::from(back.silent_ms),
            unseen: back.unseen.into(),
        };
        pretend(&control, Pretended::Trouble(Trouble { late, left_out, ndi, back })).await
    };
    let computer = async |State(control): State<Control>, Json(body): Json<Computer>| {
        pretend(&control, Pretended::Computer(body)).await
    };
    let restreamer = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Restreamer(body.works)).await
    };
    let disk = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Disk(body.works)).await
    };
    let room = async |State(control): State<Control>, Json(body): Json<RoomBody>| {
        pretend(&control, Pretended::Room(body.hours)).await
    };
    let drawn = async move || {
        let Wants { addresses: [pre, post], reloads: [first, second] } = pages.borrow().clone();
        let page = |address, reloads| Page { address, reloads };
        Json(BTreeMap::from([("pre", page(pre, first)), ("post", page(post, second))]))
    };
    Router::new()
        .route("/sim/pages", get(drawn))
        .route("/sim/sources/{id}/signal", put(signal))
        .route("/sim/inputs", put(inputs))
        .route("/sim/outputs", put(outputs))
        .route("/sim/computer", put(computer))
        .route("/sim/restreamer", put(restreamer))
        .route("/sim/disk", put(disk))
        .route("/sim/disk/room", put(room))
        .with_state(control)
}

async fn pretend(control: &Control, what: Pretended) -> StatusCode {
    match control.send(what).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}
