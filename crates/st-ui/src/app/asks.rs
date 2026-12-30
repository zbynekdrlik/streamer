//! Asks the server for what is not in the state.

use std::pin::pin;

use futures_util::future::{Either, select};
use gloo_net::http::Request;
use gloo_timers::future::TimeoutFuture;
use leptos::web_sys::{AbortController, RequestCache, RequestRedirect};
use serde::de::DeserializeOwned;

/// Nothing comes after this.
const PATIENCE_MS: u32 = 3000;

/// None when no answer that can be read came. When Cloudflare wants the person to sign in again, that waits: wstack's
/// `get` would load the page anew for it, and somebody may cut a service here. The connection goes on without it, and
/// when that ends, wstack signs in.
pub async fn get<T: DeserializeOwned>(path: &str) -> Option<T> {
    let stop = AbortController::new().ok()?;
    let request = Request::get(path)
        .abort_signal(Some(&stop.signal()))
        .cache(RequestCache::NoStore)
        .redirect(RequestRedirect::Manual)
        .build()
        .ok()?;
    let answer = pin!(async { request.send().await.ok()?.json().await.ok() });
    match select(answer, TimeoutFuture::new(PATIENCE_MS)).await {
        Either::Left((answer, _)) => answer,
        Either::Right(_) => {
            stop.abort();
            None
        }
    }
}
