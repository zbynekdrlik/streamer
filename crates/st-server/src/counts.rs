//! What is asked for apart from the state, because it changes all the time.

use aide::axum::ApiRouter;
use aide::axum::routing::get_with;
use aide::transform::TransformOperation;
use axum::Json;
use axum::extract::State as Shared;
use st_api::{Ask, Computer, Failed, Inputs, Outputs, StreamerApi};
use wstack_state::Link;

use crate::{Ndi, Pulse};

#[derive(Clone)]
pub(crate) struct Counts {
    pub link: Link<StreamerApi>,
    pub ndi: Option<Ndi>,
    pub pulse: Pulse,
}

impl Counts {
    pub(crate) fn routes(self) -> ApiRouter {
        fn say<'a>(op: TransformOperation<'a>, what: &'static str) -> TransformOperation<'a> {
            op.tag("State").summary(what)
        }
        ApiRouter::new()
            .api_route("/inputs", get_with(inputs, |op| say(op, "What comes from the strih, counted")))
            .api_route("/outputs", get_with(outputs, |op| say(op, "What goes out, counted")))
            .api_route("/computer", get_with(computer, |op| say(op, "How the computer and its programs are")))
            .with_state(self)
    }

    pub(crate) async fn outputs(&self) -> Result<Outputs, Failed> {
        let mut outputs: Outputs = self.link.ask(Ask::Outputs).await?;
        if let Some(ndi) = &self.ndi {
            outputs.ndi = ndi.now();
        }
        Ok(outputs)
    }
}

async fn inputs(Shared(counts): Shared<Counts>) -> Result<Json<Inputs>, Failed> {
    counts.link.ask(Ask::Inputs).await.map(Json)
}

async fn outputs(Shared(counts): Shared<Counts>) -> Result<Json<Outputs>, Failed> {
    counts.outputs().await.map(Json)
}

async fn computer(Shared(counts): Shared<Counts>) -> Json<Computer> {
    Json(counts.pulse.now().await)
}
