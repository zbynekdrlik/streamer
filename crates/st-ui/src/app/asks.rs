//! Asks the server for what is not in the state.

use std::pin::pin;

use futures_util::future::{Either, select};
use gloo_net::http::Request;
use gloo_timers::future::TimeoutFuture;
use leptos::web_sys::{AbortController, RequestCache, RequestRedirect, ResponseType};
use serde::de::DeserializeOwned;

/// Nothing comes after this.
const PATIENCE_MS: u32 = 3000;

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silent {
    /// None that can be read came.
    Nothing,
    /// Cloudflare wants the person to sign in again.
    SignedOut,
}

/// When somebody has to sign in again, that waits: wstack's `get` would load the page anew for it, and somebody may cut
/// a service here. The connection goes on without it, and when that ends, wstack signs in.
pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Silent> {
    ask(path).await.unwrap_or(Err(Silent::Nothing))
}

async fn ask<T: DeserializeOwned>(path: &str) -> Option<Result<T, Silent>> {
    let stop = AbortController::new().ok()?;
    let request = Request::get(path)
        .abort_signal(Some(&stop.signal()))
        .cache(RequestCache::NoStore)
        .redirect(RequestRedirect::Manual)
        .build()
        .ok()?;
    let answer = pin!(async {
        let answer = request.send().await.ok()?;
        if answer.type_() == ResponseType::Opaqueredirect {
            return Some(Err(Silent::SignedOut));
        }
        answer.json().await.ok().map(Ok)
    });
    match select(answer, TimeoutFuture::new(PATIENCE_MS)).await {
        Either::Left((answer, _)) => answer,
        Either::Right(_) => {
            stop.abort();
            None
        }
    }
}
