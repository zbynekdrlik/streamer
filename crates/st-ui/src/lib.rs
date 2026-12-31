//! The page of streamer in a browser, on a computer, a tablet and a phone. A client of API v1 like any other.
//!
//! What it shows and what it asks for are plain rules with tests of their own ([`control`], [`panel`], [`state`],
//! [`settings`], [`words`]). `app` only draws them. The connection, the live picture, the player of the sound and the look are wstack's.

mod app;
pub mod control;
pub mod panel;
pub mod settings;
pub mod state;
pub mod words;

use wasm_bindgen::prelude::wasm_bindgen;

/// The start of the page.
#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    wstack_look::page::look();
    leptos::mount::mount_to_body(app::App);
}
