//! The live picture for the pages: what goes out, the preview and each source, all in one ([`st_api::VIEW`]).

use std::future::pending;
use std::path::Path;

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use st_api::VIEW_RATES;
use tokio::sync::watch;
use wstack_view::{Rates, Upgrade, View};

/// Gives a page the picture of `streamer-view`, which works only while somebody watches.
pub struct Eyes(View);

impl Eyes {
    /// Of a program that gives it at `socket`. It need not be there yet. Has to be called inside of tokio.
    pub fn to(socket: &Path) -> Self {
        Self(View::new(socket, &rates()))
    }

    /// There is no picture, and each page is told so. Has to be called inside of tokio.
    pub fn shut() -> Self {
        Self(View::only_while(watch::channel(false).1, Path::new(""), &rates()))
    }

    pub(crate) fn routes(self) -> Router {
        // Everybody who comes to the page may see it.
        let show = async |State(view): State<View>, page: Upgrade| view.answer(page, pending());
        Router::new().route("/view", get(show)).with_state(self.0)
    }
}

fn rates() -> Rates {
    Rates::new(VIEW_RATES.0, &VIEW_RATES.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_the_rates_that_the_card_is_given() {
        assert_eq!(rates().steps(), [10_000_000, 5_000_000, 3_000_000, 1_500_000]);
    }
}
