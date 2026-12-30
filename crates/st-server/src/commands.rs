//! Each command over HTTP too, for a script and for a button that can only send a request.

use aide::axum::ApiRouter;
use aide::axum::routing::post_with;
use axum::extract::State as Shared;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use st_api::{Command, Outcome, StreamerApi};
use wstack_state::{Body, Door, Who};

type App = Door<StreamerApi>;

pub(crate) fn routes() -> ApiRouter<App> {
    let routes = add(ApiRouter::new(), "/preview", "Puts a source into the preview", Command::Preview);
    let routes = add(routes, "/take", "Puts the preview on the air", Command::Take);
    let routes = add(routes, "/program", "Puts a source straight on the air", Command::Program);
    let routes = add(routes, "/broadcast", "Begins or ends the broadcast", Command::Broadcast);
    let routes = add(routes, "/recording", "Begins or ends the recording by hand", Command::Recording);
    let routes = add(routes, "/settings", "Changes the settings that it names", Command::Settings);
    add(routes, "/reload", "Loads the page that is PRE or POST anew", Command::Reload)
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
