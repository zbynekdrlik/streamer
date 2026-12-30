//! What only the simulator has, apart from streamer's API.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::put;
use axum::{Json, Router};
use serde::Deserialize;
use st_api::{Signal, SourceId};
use tokio::sync::mpsc;

use crate::{Missing, Pretended};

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

#[derive(Deserialize)]
struct WorksBody {
    works: bool,
}

#[derive(Deserialize)]
struct RoomBody {
    hours: u32,
}

pub fn router(control: Control) -> Router {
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
    let restreamer = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Restreamer(body.works)).await
    };
    let disk = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Disk(body.works)).await
    };
    let room = async |State(control): State<Control>, Json(body): Json<RoomBody>| {
        pretend(&control, Pretended::Room(body.hours)).await
    };
    Router::new()
        .route("/sim/sources/{id}/signal", put(signal))
        .route("/sim/inputs", put(inputs))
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
