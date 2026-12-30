//! dcontroller's contract for the services on the rig, version 2 (`docs/rig-service-contract.md` there): how streamer is,
//! and its settings. dcontroller's Map reads every service in this one way. Whoever wants more has the API v1.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fmt, fs};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::State as Shared;
use axum::http::header::{CONTENT_TYPE, ETAG, IF_MATCH};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use rig_service::{CONTRACT, Machine, PowerState, etag, if_match_allows, machine_from_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use st_api::{AlertCode, Ask, Changed, ErrorCode, Failed, MAX_FADE_MS, Settings, State, StreamerApi};
use tokio::time::timeout;
use tracing::{info, warn};
use wstack_https::Https;
use wstack_state::{Code, Link, OneLine, Who};

use crate::https::{Secure, trouble};

/// The version of what the settings mean. dcontroller keeps them with a scene, and puts them back only in the same one.
const SHAPE: u32 = 1;
/// How long the settings may take to come, and how many bytes they have at most.
const PATIENCE: Duration = Duration::from_secs(3);
const LONGEST: usize = 65_536;

/// How the server knows on which computer it runs.
#[derive(Clone, Debug)]
pub enum Identity {
    Known(Machine),
    /// It is written in this file, and read for each status: a computer can get its addresses later.
    In(PathBuf),
}

impl Identity {
    /// The name alone, without an address.
    pub fn named(name: &str) -> Self {
        Self::Known(Machine { name: name.into(), addresses: Vec::new() })
    }

    fn machine(&self) -> Result<Machine, String> {
        match self {
            Self::Known(machine) => Ok(machine.clone()),
            Self::In(file) => {
                let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
                machine_from_json(&text)
            }
        }
    }
}

struct Rig {
    version: String,
    /// Another one with every start of the server.
    run_id: String,
    identity: Identity,
    link: Link<StreamerApi>,
}

type App = Arc<Rig>;

pub(crate) fn routes(version: &str, identity: Identity, link: Link<StreamerApi>) -> Router {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let run_id = format!("{:x}", since.as_nanos());
    Router::new()
        .route("/api/status", get(status))
        .route("/api/config", get(read).put(write))
        .route("/api/schema", get(schema))
        .route("/api/sources", get(sources))
        .with_state(Arc::new(Rig { version: version.into(), run_id, identity, link }))
}

#[derive(Serialize)]
struct Status {
    app: &'static str,
    version: String,
    run_id: String,
    health: Health,
    /// Sentences for people, in Slovak.
    problems: Vec<String>,
    contract: u32,
    /// Not here when the computer does not say which one it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    machine: Option<Machine>,
    state: PowerState,
    switchable: bool,
    /// The page under its public name, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    https: Option<Https>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
enum Health {
    Ok,
    Warn,
    Bad,
}

impl Health {
    fn of(alert: AlertCode) -> Self {
        match alert {
            // What the viewers or the archive do not get.
            AlertCode::BroadcastDown | AlertCode::RecordingFailed => Self::Bad,
            _ => Self::Warn,
        }
    }
}

async fn status(Shared(rig): Shared<App>, secure: Option<Extension<Secure>>) -> Json<Status> {
    let (mut health, mut problems) = match rig.link.watch().await {
        Ok(watch) => look(&watch.state),
        Err(failed) => (Health::Bad, vec![format!("Streamer neodpovedá: {}", failed.error.message)]),
    };
    let machine = match rig.identity.machine() {
        Ok(machine) => Some(machine),
        Err(e) => {
            health = health.max(Health::Warn);
            problems.push(format!("Nevedno, na ktorom počítači streamer beží: {e}"));
            None
        }
    };
    let https = secure.map(|Extension(secure)| secure.now());
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    if let Some(trouble) = https.as_ref().and_then(|https| trouble(https, since.as_secs())) {
        health = health.max(Health::Warn);
        problems.push(trouble);
    }
    Json(Status {
        app: "streamer",
        version: rig.version.clone(),
        run_id: rig.run_id.clone(),
        health,
        problems,
        contract: CONTRACT,
        machine,
        state: PowerState::On,
        // One command of mediabox changes between OBS and streamer. Without both the house has no broadcast.
        switchable: false,
        https,
    })
}

fn look(state: &State) -> (Health, Vec<String>) {
    let worst = state.alerts.iter().map(|alert| Health::of(alert.code)).max();
    (worst.unwrap_or(Health::Ok), state.alerts.iter().map(|alert| alert.text.clone()).collect())
}

/// The settings as dcontroller has them.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    version: u32,
    fade_ms: u32,
}

impl From<Settings> for Config {
    fn from(Settings { fade_ms }: Settings) -> Self {
        Self { version: SHAPE, fade_ms }
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}

/// With a tag that changes with them.
impl IntoResponse for Config {
    fn into_response(self) -> Response {
        let text = self.to_string();
        let headers = [(ETAG, etag(&text)), (CONTENT_TYPE, "application/json".into())];
        (headers, text).into_response()
    }
}

struct Refused(StatusCode, String);

impl Refused {
    fn wrong(why: impl fmt::Display) -> Self {
        Self(StatusCode::BAD_REQUEST, why.to_string())
    }

    fn stale() -> Self {
        Self(StatusCode::PRECONDITION_FAILED, "the settings have changed since they were read".into())
    }
}

impl From<Failed> for Refused {
    fn from(failed: Failed) -> Self {
        Self(StatusCode::SERVICE_UNAVAILABLE, failed.error.message)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

async fn read(Shared(rig): Shared<App>) -> Result<Config, Refused> {
    Ok(rig.link.ask::<Settings>(Ask::Settings).await?.into())
}

async fn write(
    Shared(rig): Shared<App>,
    who: Who,
    headers: HeaderMap,
    body: Body,
) -> Result<Config, Refused> {
    // It goes on when the client leaves, so that every change is in the log.
    let work = tokio::spawn(async move {
        let written = change(&rig.link, who.name(), &headers, body).await;
        match &written {
            Ok((before, new)) => info!(client = %who, "the settings are {new}, before {before}"),
            Err(Refused(_, why)) => warn!(client = %who, "refused settings: {}", OneLine(why)),
        }
        written
    });
    let broken = |e| Refused(StatusCode::INTERNAL_SERVER_ERROR, format!("{e}"));
    work.await.map_err(broken)?.map(|(_, new)| new)
}

async fn whole(body: Body) -> Result<Bytes, Refused> {
    match timeout(PATIENCE, to_bytes(body, LONGEST)).await {
        Ok(read) => read.map_err(|e| Refused::wrong(format!("the settings did not come: {e}"))),
        Err(_) => Err(Refused::wrong("the rest of the settings did not come")),
    }
}

/// Gives what was there before and what is there now.
async fn change(
    link: &Link<StreamerApi>,
    client: Option<&str>,
    headers: &HeaderMap,
    body: Body,
) -> Result<(Config, Config), Refused> {
    let body = whole(body).await?;
    // It says which field is wrong.
    let from = &mut serde_json::Deserializer::from_slice(&body);
    let config: Config = serde_path_to_error::deserialize(&mut *from).map_err(Refused::wrong)?;
    from.end().map_err(Refused::wrong)?;
    if config.version != SHAPE {
        return Err(Refused::wrong(format!("version {} is not {SHAPE}", config.version)));
    }
    let known = headers.get(IF_MATCH).ok_or_else(|| Refused::wrong("If-Match with the ETag is missing"))?;
    let was: Settings = link.ask(Ask::Settings).await?;
    let before = Config::from(was.clone());
    if !known.to_str().is_ok_and(|known| if_match_allows(known, &etag(&before.to_string()))) {
        return Err(Refused::stale());
    }
    let new = Settings { fade_ms: config.fade_ms };
    match link.ask(Ask::Change { was, new, client: client.map(String::from) }).await? {
        Changed::Done => Ok((before, config)),
        // Somebody was faster.
        Changed::Stale => Err(Refused::stale()),
        Changed::Refused { code: ErrorCode::BadRequest, message } => {
            Err(Refused::wrong(format!("fadeMs: {message}")))
        }
        Changed::Refused { code, message } => {
            let status = StatusCode::from_u16(code.status()).unwrap_or(StatusCode::BAD_REQUEST);
            Err(Refused(status, message))
        }
    }
}

async fn schema() -> Json<Value> {
    Json(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "streamer",
        "type": "object",
        "properties": {
            "version": {"type": "integer", "const": SHAPE, "readOnly": true},
            "fadeMs": {
                "type": "integer",
                "title": "Dĺžka prelínania",
                "description": "Platí, keď ju nepovie sám príkaz",
                "unit": "ms",
                "minimum": 0,
                "maximum": MAX_FADE_MS,
            },
        },
        "required": ["version", "fadeMs"],
        "additionalProperties": false,
    }))
}

/// Nothing in the settings is chosen from a list.
async fn sources() -> Json<Value> {
    Json(json!({"errors": []}))
}
