use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use wstack_listen::send::{Beat, Line, newest, within};

use super::{Ears, Inner};

/// For whoever listens while there is nothing.
const NO_SOUND: &str = "Zvuk neprichádza, streamer neodpovedá";
/// The same for what goes out.
const NO_OUTPUT: &str = "Zvuk výstupu sa nevracia";

/// A page only answers pings and says goodbye.
const LONGEST: usize = 1024;

/// Beside the rest of the API, which describes only what is asked for with a request.
pub(super) fn routes(ears: Ears) -> Router {
    let levels = async |State(ears): State<Ears>, page: WebSocketUpgrade| {
        show(page, ears, |it| (&it.levels, &it.preview.is_there), Message::Text, "{}")
    };
    let program = async |State(ears): State<Ears>, page: WebSocketUpgrade| {
        show(page, ears, |it| (&it.program.packets, &it.program.is_there), Message::Binary, NO_OUTPUT)
    };
    let preview = async |State(ears): State<Ears>, page: WebSocketUpgrade| {
        show(page, ears, |it| (&it.preview.packets, &it.preview.is_there), Message::Binary, NO_SOUND)
    };
    Router::new()
        .route("/levels", get(levels))
        .route("/listen/program", get(program))
        .route("/listen/preview", get(preview))
        .with_state(ears)
}

/// What a page follows, and whether anything of it comes.
pub(super) type What<T> = fn(&Inner) -> (&broadcast::Sender<T>, &watch::Sender<bool>);

/// Gives a page one of the three. `nothing` is said while nothing of it comes.
fn show<T: Clone + Send + 'static>(
    page: WebSocketUpgrade,
    ears: Ears,
    what: What<T>,
    message: fn(T) -> Message,
    nothing: &'static str,
) -> Response {
    page.max_message_size(LONGEST).max_frame_size(LONGEST).on_upgrade(move |page| async move {
        let (follows, is_there) = ears.follow(what);
        // It ends with the page, which is no fault.
        let _ = tell(page, follows, is_there, message, nothing).await;
    })
}

async fn tell<T: Clone>(
    mut page: WebSocket,
    mut follows: broadcast::Receiver<T>,
    is_there: watch::Receiver<bool>,
    message: fn(T) -> Message,
    nothing: &'static str,
) -> Result<(), axum::Error> {
    let mut line = Line::new();
    loop {
        let next = tokio::select! {
            packet = newest(&mut follows) => match packet {
                Ok(packet) if line.takes() => message(packet),
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return Ok(()),
            },
            beat = line.beat() => match beat {
                Beat::Ping(number) => Message::Ping(number.into()),
                Beat::Say(_) if *is_there.borrow() => continue,
                Beat::Say(_) => Message::Text(nothing.into()),
                Beat::Gone => return Ok(()),
            },
            said = page.recv() => {
                match said.transpose()? {
                    Some(Message::Pong(number)) => line.pong(&number),
                    Some(Message::Close(_)) | None => return Ok(()),
                    Some(_) => line.heard(),
                }
                continue;
            }
        };
        if !within(page.send(next)).await {
            return Ok(());
        }
    }
}
