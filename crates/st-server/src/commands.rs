//! Each command over HTTP too, for a script and for a button that can only send a request, and what is asked for apart
//! from the state.

use aide::axum::ApiRouter;
use aide::axum::routing::{get_with, post_with};
use axum::Json;
use axum::extract::State as Shared;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use st_api::{Ask, Command, Failed, Inputs, Outcome, StreamerApi};
use wstack_state::{Body, Door, Who};

type App = Door<StreamerApi>;

pub(crate) fn routes() -> ApiRouter<App> {
    let about = "What comes from the strih, counted";
    let routes =
        ApiRouter::new().api_route("/inputs", get_with(inputs, move |op| op.tag("State").summary(about)));
    let routes = add(routes, "/preview", "Puts a source into the preview", Command::Preview);
    let routes = add(routes, "/take", "Puts the preview on the air", Command::Take);
    let routes = add(routes, "/program", "Puts a source straight on the air", Command::Program);
    let routes = add(routes, "/broadcast", "Begins or ends the broadcast", Command::Broadcast);
    add(routes, "/recording", "Begins or ends the recording by hand", Command::Recording)
}

async fn inputs(Shared(door): Shared<App>) -> Result<Json<Inputs>, Failed> {
    door.link().ask(Ask::Inputs).await.map(Json)
}

/// The body has the `args` of the command.
fn add<Args: DeserializeOwned + JsonSchema + Send + 'static>(
    routes: ApiRouter<App>,
    path: &str,
    summary: &'static str,
    command: fn(Args) -> Command,
) -> ApiRouter<App> {
    let run = async move |Shared(door): Shared<App>, who: Who, Body(args): Body<Args>| -> Outcome {
        door.run(&who, command(args)).await
    };
    routes.api_route(path, post_with(run, move |op| op.tag("Commands").summary(summary)))
}
