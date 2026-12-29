//! Draws the page.

mod control;
mod film;
mod sound;

use std::time::Duration;

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use leptos::wasm_bindgen::JsCast;
use st_api::StreamerApi;
use web_sys::HtmlButtonElement;
use wstack_look::page::{How, Message, Said};
use wstack_state::page::{Page, Remote};

use crate::{control as rules, words};
use control::Control;

type Streamer = Remote<StreamerApi>;

const PAGE: Page<StreamerApi> = Page {
    client: String::new(),
    version: env!("CARGO_PKG_VERSION"),
    status: "/api/status",
    words: words::notice,
};

#[component]
pub fn App() -> impl IntoView {
    // Its name says that a person is there, and so it may touch PRO.
    let remote = Streamer::start(Page { client: "page".into(), ..PAGE });
    provide_context(remote);
    let clock = Clock::start(remote);
    provide_context(clock);
    window_event_listener(leptos::ev::keydown, press_once);

    let said = RwSignal::new(None);
    Effect::new(move |_| {
        if let Some(words) = remote.notice.get() {
            said.set(Some(Said::new(How::Bad, words)));
        }
    });

    let state = remote.show(|_| ());
    let broadcast = remote.show(|state| state.broadcast.on);
    let on_air = remote.show(rules::on_air);
    // Without a connection nobody knows whether it is so.
    let is_live = move || !remote.is_away.get() && broadcast.get() == Some(true);
    let on_air = move || on_air.get().filter(|_| !remote.is_away.get());
    let box_name = remote.show(|state| state.box_name.clone());
    let version = move || remote.server.get().map(|it| format!("v{}", it.version));
    view! {
        <div class="app" class:is-live=is_live class:away=remote.is_away>
            <header class="bar">
                <b class="app-name">"streamer"</b>
                <News/>
                {move || on_air().map(|(words, mood)| view! {
                    <span class="on-air" data-mood=format!("{mood:?}")>{words}</span>
                })}
                <span class="box">{box_name}</span>
                <span id="version">{version}</span>
                <span class="clock">{move || clock.time()}</span>
            </header>
            <Show
                when=move || state.get().is_some()
                fallback=move || view! { <p class="wait">{move || words::waiting(remote.is_off.get())}</p> }
            >
                <Control/>
            </Show>
        </div>
        <Message said/>
    }
}

/// What is wrong now, or that nothing is. Only the first one has room.
#[component]
fn News() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let alerts = remote.show(|state| state.alerts.iter().map(|it| it.text.clone()).collect::<Vec<_>>());
    let news = Memo::new(move |_| {
        let mut all = alerts.get()?;
        if remote.is_away.get() {
            all.insert(0, words::lost(remote.is_off.get()).into());
        }
        Some(all)
    });
    let first = move || {
        let all = news.get()?;
        let Some(first) = all.first() else {
            return Some(view! { <p class="all-well"><i class="dot"></i>"Všetko ide"</p> }.into_any());
        };
        let more = (all.len() > 1).then(|| view! { <b>{format!("+{}", all.len() - 1)}</b> });
        let whole = all.join("\n");
        Some(view! { <p class="alert" title=whole><i class="dot bad"></i><span>{first.clone()}</span>{more}</p> }.into_any())
    };
    view! { <div class="news" role="alert">{first}</div> }
}

/// Now, in ms since 1970 by the clock of the server: that of a phone can be wrong. How wrong it is, is known a moment
/// after the page has begun, and whoever follows this hears of it.
fn now_ms(remote: Streamer) -> u64 {
    (js_sys::Date::now() - remote.ahead.get()) as u64
}

/// The time, by the clock of the server.
#[derive(Clone, Copy)]
struct Clock(RwSignal<f64>);

impl Clock {
    fn start(remote: Streamer) -> Self {
        let now = move || js_sys::Date::now() - remote.ahead.get_untracked();
        let clock = RwSignal::new(now());
        set_interval(move || clock.set(now()), Duration::from_millis(250));
        Self(clock)
    }

    /// In ms since 1970.
    fn ms(self) -> u64 {
        self.0.get() as u64
    }

    /// Such as `10:23:45`.
    fn time(self) -> String {
        let at = js_sys::Date::new(&self.0.get().into());
        format!("{}:{:02}:{:02}", at.get_hours(), at.get_minutes(), at.get_seconds())
    }
}

/// A browser presses a button again and again while Enter is held. Here every press can change what goes out.
fn press_once(event: KeyboardEvent) {
    let is_button = event.target().is_some_and(|it| it.has_type::<HtmlButtonElement>());
    if event.repeat() && is_button {
        event.prevent_default();
    }
}
