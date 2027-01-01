//! The live pictures for the pages: the output as it comes back, and the preview with each source ([`st_api::VIEW`]).

use std::future::pending;
use std::path::Path;

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use st_api::{PROGRAM_RATES, VIEW_RATES};
use tokio::sync::watch;
use wstack_view::{Rates, Upgrade, View};

/// Gives a page the pictures of `streamer-view` and `streamer-final`, which draw them only while somebody watches.
pub struct Eyes {
    /// The preview and the sources.
    page: View,
    /// What goes out.
    program: View,
}

impl Eyes {
    /// Of programs that give them at these sockets. They need not be there yet. Without a socket there is no picture, and
    /// each page is told so. Has to be called inside of tokio.
    pub fn to(page: Option<&Path>, program: Option<&Path>) -> Self {
        let view = |socket: Option<&Path>, rates| match socket {
            Some(socket) => View::new(socket, rates),
            None => View::only_while(watch::channel(false).1, Path::new(""), rates),
        };
        let [of_page, of_program] = rates();
        Self { page: view(page, &of_page), program: view(program, &of_program) }
    }

    pub(crate) fn routes(self) -> Router {
        // Everybody who comes to the page may see it.
        let show = async |State(view): State<View>, page: Upgrade| view.answer(page, pending());
        let of = |path, view| Router::new().route(path, get(show)).with_state(view);
        of("/view", self.page).merge(of("/view/program", self.program))
    }
}

fn rates() -> [Rates; 2] {
    [VIEW_RATES, PROGRAM_RATES].map(|(full, steps)| Rates::new(full, &steps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_the_rates_that_the_card_is_given() {
        let [page, program] = rates();
        assert_eq!(page.steps(), [7_000_000, 4_000_000, 2_000_000, 1_000_000]);
        assert_eq!(program.steps(), [16_000_000, 8_000_000, 4_000_000, 2_000_000]);
    }
}
