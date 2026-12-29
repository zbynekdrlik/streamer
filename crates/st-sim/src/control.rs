//! What only the simulator has, apart from streamer's API.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::put;
use axum::{Json, Router};
use serde::Deserialize;
use st_api::{Signal, SourceId};
use tokio::sync::mpsc;

use crate::Pretended;

type Control = mpsc::Sender<Pretended>;

#[derive(Deserialize)]
struct SignalBody {
    signal: Signal,
}

#[derive(Deserialize)]
struct WorksBody {
    works: bool,
}

pub fn router(control: Control) -> Router {
    let signal = async |State(control): State<Control>, Path(source), Json(body): Json<SignalBody>| {
        // One that is not known here would be forgotten without a word.
        if source == SourceId::Unknown || body.signal == Signal::Unknown {
            return StatusCode::BAD_REQUEST;
        }
        pretend(&control, Pretended::Signal(source, body.signal)).await
    };
    let restreamer = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Restreamer(body.works)).await
    };
    let disk = async |State(control): State<Control>, Json(body): Json<WorksBody>| {
        pretend(&control, Pretended::Disk(body.works)).await
    };
    Router::new()
        .route("/sim/sources/{id}/signal", put(signal))
        .route("/sim/restreamer", put(restreamer))
        .route("/sim/disk", put(disk))
        .with_state(control)
}

async fn pretend(control: &Control, what: Pretended) -> StatusCode {
    match control.send(what).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}
