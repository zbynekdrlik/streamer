//! dcontroller's contract for the services on the rig, version 2 (`docs/rig-service-contract.md` there): how streamer is,
//! and its settings. dcontroller's Map reads every service in this one way. Whoever wants more has the API v1.

use std::ops::RangeInclusive;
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
use st_api::{
    Alert, AlertCode, Ask, Changed, Failed, NdiOutput, Program, ProgramId, Runs, Settings, Signal, State,
    StreamerApi,
};
use tokio::time::timeout;
use tracing::{info, warn};
use wstack_https::Https;
use wstack_state::{Code, Link, OneLine, Who};

use crate::counts::Counts;
use crate::https::{Secure, trouble};
use crate::pulse::unit;

/// The version of what the settings mean. dcontroller keeps them with a scene, and puts them back only in the same one.
const SHAPE: u32 = 2;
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
    counts: Counts,
}

type App = Arc<Rig>;

pub(crate) fn routes(version: &str, identity: Identity, counts: Counts) -> Router {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let run_id = format!("{:x}", since.as_nanos());
    Router::new()
        .route("/api/status", get(status))
        .route("/api/config", get(read).put(write))
        .route("/api/schema", get(schema))
        .route("/api/sources", get(sources))
        .with_state(Arc::new(Rig { version: version.into(), run_id, identity, counts }))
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

/// An outage is an alert already.
fn has_to_come_back(alerts: &[Alert]) -> bool {
    !alerts.iter().any(|alert| alert.code == AlertCode::BroadcastDown)
}

async fn status(Shared(rig): Shared<App>, secure: Option<Extension<Secure>>) -> Json<Status> {
    // Each says within a second that it knows nothing, and whoever asks for this waits for two.
    let counts = &rig.counts;
    let (engine, programs, ndi) = tokio::join!(counts.link.watch(), counts.pulse.programs(), counts.ndi());
    // Without an engine nothing comes back.
    let back =
        counts.returns.trouble(engine.as_ref().is_ok_and(|watch| has_to_come_back(&watch.state.alerts)));
    let (mut health, mut problems) = match engine {
        Ok(watch) => look(&watch.state),
        Err(failed) => (Health::Bad, vec![format!("Streamer neodpovedá: {}", failed.error.message)]),
    };
    let beside = beside(&programs, ndi.as_ref().map(Option::as_ref), back);
    if !beside.is_empty() {
        health = health.max(Health::Warn);
        problems.extend(beside);
    }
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

/// What is wrong beside the engine, which hears nothing of it. `ndi` is as in [`Counts::ndi`], and `back` is what is wrong
/// with the output that comes back.
fn beside(programs: &[Program], ndi: Option<Option<&NdiOutput>>, back: Option<&str>) -> Vec<String> {
    let how = |it: &Program| match it.state {
        Runs::Fails => Some("padá a spúšťa sa znova"),
        // It is not the first start, and perhaps none succeeds.
        Runs::Starts if it.restarts > 0 => Some("padá a spúšťa sa znova"),
        Runs::Off => Some("nebeží"),
        Runs::Runs | Runs::Starts | Runs::Unknown => None,
    };
    let of = |it: &Program| {
        let what = match it.id {
            ProgramId::Engine => "obraz a vysielanie",
            ProgramId::Out => "záznam",
            ProgramId::Ndi => "NDI",
            ProgramId::Pages => "stránky PRE a POST",
            ProgramId::View => "živý obraz na stránke",
            ProgramId::Final => "kontrolu výstupu",
            ProgramId::Unknown => return None,
        };
        Some(format!("Program pre {what} ({}) {}", unit(it.id), how(it)?))
    };
    let mut problems: Vec<_> = programs.iter().filter_map(of).collect();
    if programs.is_empty() {
        problems.push("Nedá sa zistiť, ako bežia programy streamera".into());
    }
    // It is said once why something does not go.
    let is_told = |id| programs.iter().any(|it| it.id == id && how(it).is_some());
    let ndi = match ndi {
        Some(None) => Some("NDI neodpovedá".into()),
        Some(Some(it)) if it.signal != Signal::Ok => {
            Some(format!("NDI nejde: {}", it.error.as_deref().unwrap_or("nevedno prečo")))
        }
        _ => None,
    };
    problems.extend(ndi.filter(|_| !is_told(ProgramId::Ndi)));
    problems.extend(back.filter(|_| !is_told(ProgramId::Final)).map(String::from));
    problems
}

/// The settings as dcontroller has them.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    version: u32,
    fade_ms: u32,
    pre: String,
    post: String,
    tail_ms: u32,
    keep_free_gb: u32,
    sound_ms: u32,
}

/// So much every version of them has.
#[derive(Deserialize)]
struct Shape {
    version: u32,
}

impl From<Settings> for Config {
    fn from(Settings { fade_ms, pre, post, tail_ms, keep_free_gb, sound_ms }: Settings) -> Self {
        Self { version: SHAPE, fade_ms, pre, post, tail_ms, keep_free_gb, sound_ms }
    }
}

impl From<Config> for Settings {
    fn from(Config { version: _, fade_ms, pre, post, tail_ms, keep_free_gb, sound_ms }: Config) -> Self {
        Self { fade_ms, pre, post, tail_ms, keep_free_gb, sound_ms }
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
    Ok(rig.counts.link.ask::<Settings>(Ask::Settings).await?.into())
}

async fn write(
    Shared(rig): Shared<App>,
    who: Who,
    headers: HeaderMap,
    body: Body,
) -> Result<Config, Refused> {
    // It goes on when the client leaves, so that every change is in the log.
    let work = tokio::spawn(async move {
        let written = change(&rig.counts.link, who.name(), &headers, body).await;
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
    // Settings of another version also have other fields, and those would be said instead of it.
    if let Ok(Shape { version }) = serde_json::from_slice(&body)
        && version != SHAPE
    {
        return Err(Refused::wrong(format!("version {version} is not {SHAPE}")));
    }
    // It says which field is wrong.
    let from = &mut serde_json::Deserializer::from_slice(&body);
    let config: Config = serde_path_to_error::deserialize(&mut *from).map_err(Refused::wrong)?;
    from.end().map_err(Refused::wrong)?;
    let known = headers.get(IF_MATCH).ok_or_else(|| Refused::wrong("If-Match with the ETag is missing"))?;
    let was: Settings = link.ask(Ask::Settings).await?;
    let before = Config::from(was.clone());
    if !known.to_str().is_ok_and(|known| if_match_allows(known, &etag(&before.to_string()))) {
        return Err(Refused::stale());
    }
    let new = Settings::from(config);
    match link.ask(Ask::Change { was, new: new.clone(), client: client.map(String::from) }).await? {
        Changed::Done => Ok((before, new.into())),
        // Somebody was faster.
        Changed::Stale => Err(Refused::stale()),
        Changed::Refused { code, message } => {
            let status = StatusCode::from_u16(code.status()).unwrap_or(StatusCode::BAD_REQUEST);
            Err(Refused(status, message))
        }
    }
}

/// The sound may be put right during a broadcast. dcontroller has a button for it only when this says so, and then it
/// must not be refused. Nobody can press it when the engine does not answer. A press on its page comes from
/// `dcontroller-page`, or `mcontrol-page` when that program has its new name.
async fn schema(Shared(rig): Shared<App>) -> Json<Value> {
    let is_person = |name: &str| rig.counts.link.ask::<bool>(Ask::IsPerson { client: name.into() });
    let (old, new) = tokio::join!(is_person("dcontroller-page"), is_person("mcontrol-page"));
    let is_live = [old, new].into_iter().flatten().any(|is_person| is_person);
    let number = |title: &str, unit: &str, all: RangeInclusive<u32>| {
        let (least, most) = all.into_inner();
        json!({"type": "integer", "title": title, "unit": unit, "minimum": least, "maximum": most})
    };
    let address = |title: &str| {
        let about = "Prázdna, keď taká stránka nie je";
        json!({"type": "string", "title": title, "description": about, "maxLength": Settings::LONGEST_ADDRESS})
    };
    let mut sound = number("Ako dlho čaká zvuk na obraz", "ms", Settings::SOUND_MS);
    if is_live {
        sound["x-live"] = true.into();
    }
    Json(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "streamer",
        "type": "object",
        "properties": {
            "version": {"type": "integer", "const": SHAPE, "readOnly": true},
            "fadeMs": number("Dĺžka prelínania", "ms", Settings::FADE_MS),
            "pre": address("Adresa stránky PRE"),
            "post": address("Adresa stránky POST"),
            "tailMs": number("Koľko sa nahráva ešte po strihu na POST", "ms", Settings::TAIL_MS),
            "keepFreeGb": number("Koľko miesta na disku ostane voľného", "GB", Settings::KEEP_FREE_GB),
            "soundMs": sound,
        },
        "required": ["version", "fadeMs", "pre", "post", "tailMs", "keepFreeGb", "soundMs"],
        "additionalProperties": false,
    }))
}

/// Nothing in the settings is chosen from a list.
async fn sources() -> Json<Value> {
    Json(json!({"errors": []}))
}

#[cfg(test)]
mod tests {
    use st_beside::back::backs;

    use super::*;
    use crate::{Pulse, Returns};

    /// Whoever asks for it gives up after two seconds, and then says that streamer is gone.
    #[tokio::test]
    async fn a_status_comes_while_the_graphics_card_and_the_engine_hang() {
        let (link, _requests) = Link::new();
        let returns = Returns::here(&backs());
        let counts = Counts { link, ndi: None, returns, pulse: Pulse::stuck().await };
        let rig = Rig { version: "1".into(), run_id: "1".into(), identity: Identity::named("x"), counts };
        let status = status(Shared(Arc::new(rig)), None);
        let Json(status) =
            timeout(Duration::from_millis(1_800), status).await.expect("nobody waits any more");
        assert!(status.health == Health::Bad);
        assert!(status.problems[0].starts_with("Streamer neodpovedá"), "{:?}", status.problems);
    }

    #[test]
    fn in_an_outage_nobody_waits_for_the_output() {
        let of = |code| Alert { code, source: None, text: "x".into() };
        let (down, other) = (of(AlertCode::BroadcastDown), of(AlertCode::RecordingFailed));
        assert!(has_to_come_back(&[]) && has_to_come_back(std::slice::from_ref(&other)));
        assert!(!has_to_come_back(&[other, down]));
    }

    #[test]
    fn a_program_is_named_when_it_does_not_run() {
        let with = |state, restarts| vec![Program { id: ProgramId::Pages, state, since_ms: None, restarts }];
        let of = |programs: Vec<Program>| beside(&programs, None, None);
        let falls = ["Program pre stránky PRE a POST (streamer-pages.service) padá a spúšťa sa znova"];
        assert_eq!(of(with(Runs::Fails, 1)), falls);
        assert_eq!(of(with(Runs::Starts, 1)), falls, "no start may succeed");
        assert_eq!(
            of(with(Runs::Off, 0)),
            ["Program pre stránky PRE a POST (streamer-pages.service) nebeží"]
        );
        for (state, restarts) in [(Runs::Starts, 0), (Runs::Runs, 7), (Runs::Unknown, 7)] {
            assert_eq!(of(with(state, restarts)), Vec::<String>::new());
        }
        assert_eq!(of(vec![]), ["Nedá sa zistiť, ako bežia programy streamera"]);
    }

    #[test]
    fn it_is_said_once_why_something_does_not_go() {
        let of = |id, state| {
            let program = Program { id, state, since_ms: None, restarts: 0 };
            beside(&[program], Some(None), Some("nič sa nevracia"))
        };
        let (ndi, back) = ("NDI neodpovedá", "nič sa nevracia");
        assert_eq!(of(ProgramId::Ndi, Runs::Runs), [ndi, back]);
        assert_eq!(of(ProgramId::Ndi, Runs::Off), ["Program pre NDI (streamer-ndi.service) nebeží", back]);
        let of_final = of(ProgramId::Final, Runs::Off);
        assert_eq!(of_final, ["Program pre kontrolu výstupu (streamer-final.service) nebeží", ndi]);
        let all = of(ProgramId::Pages, Runs::Off);
        assert_eq!(all.len(), 3, "that is another one: {all:?}");
    }
}
