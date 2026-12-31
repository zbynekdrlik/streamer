//! Draws the page.

mod control;
mod film;
mod panel;
mod settings;
mod sound;
mod state;

use std::time::Duration;

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use leptos::wasm_bindgen::JsCast;
use st_api::StreamerApi;
use web_sys::HtmlButtonElement;
use wstack_look::page::{How, Message, Said};
use wstack_state::page::{Page, Remote};

use crate::state::{Health, Outage};
use crate::{control as rules, words};
use control::Control;
use settings::{Settings, leave};
use sound::{Heard, Hearing};
use state::{Facts, State};

type Streamer = Remote<StreamerApi>;

const PAGE: Page<StreamerApi> = Page {
    client: String::new(),
    version: env!("CARGO_PKG_VERSION"),
    status: "/api/status",
    words: words::notice,
};

/// The pages of the page. Which one is open stands in the address, so that it can be loaded anew and sent to somebody.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Control,
    State,
    Settings,
}

impl Screen {
    /// With the end of its address, its name and its picture.
    const ALL: [(Self, &str, &str, &str); 3] = [
        (Self::Control, "#", "Ovládanie", "M4 5h6v14H4zM14 5h6v14h-6z"),
        (Self::State, "#stav", "Stav", "M3 12h4l3-7 4 14 3-7h4"),
        (
            Self::Settings,
            "#nastavenia",
            "Nastavenia",
            "M4 7h10m0 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M18 7h2M4 17h2m0 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M10 17h10",
        ),
    ];

    /// The one in the address.
    fn asked() -> Self {
        let hash = window().location().hash().unwrap_or_default();
        Self::ALL.into_iter().find(|it| it.1 == hash).map_or(Self::Control, |it| it.0)
    }
}

/// Changes to another one.
#[component]
fn Screens(open: RwSignal<Screen>) -> impl IntoView {
    let one = move |(screen, to, name, picture)| {
        let is_open = move || (open.get() == screen).then_some("page");
        view! {
            <a href=to aria-current=is_open>
                <svg viewBox="0 0 24 24" aria-hidden="true"><path d=picture/></svg>
                {name}
            </a>
        }
    };
    view! { <nav class="pages">{Screen::ALL.map(one)}</nav> }
}

#[component]
pub fn App() -> impl IntoView {
    // Its name says that a person is there, and so it may touch PRO.
    let remote = Streamer::start(Page { client: "page".into(), ..PAGE });
    provide_context(remote);
    let clock = Clock::start(remote);
    provide_context(clock);
    window_event_listener(leptos::ev::keydown, press_once);
    // It goes on while somebody looks at another page.
    provide_context(Hearing::new());
    let open = RwSignal::new(Screen::asked());
    window_event_listener(leptos::ev::hashchange, move |_| {
        // What somebody typed is saved before its field goes away. Safari leaves it there when a link is pressed.
        leave(document().active_element());
        open.set(Screen::asked());
        // Each begins at its top.
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    // It is seen here also while nobody looks at it.
    let outage = RwSignal::new(Outage::default());
    Effect::new(move |_| {
        let is_away = remote.is_away.get();
        remote.state.with(|state| {
            outage.update(|outage| outage.sees(state.as_deref().filter(|_| !is_away)));
        });
    });
    provide_context(Facts::follow(remote, clock, outage));

    let said = RwSignal::new(None);
    provide_context(said);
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
                <Screens open/>
                <News/>
                <Show when=move || open.get() != Screen::Control>
                    <Heard/>
                </Show>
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
                <Show when=move || open.get() == Screen::Control>
                    <Control/>
                </Show>
                <Show when=move || open.get() == Screen::Settings>
                    <Settings/>
                </Show>
            </Show>
            <Show when=move || open.get() == Screen::State>
                <State/>
            </Show>
        </div>
        <Message said/>
    }
}

/// What is wrong now, or that nothing is. Only the first one has room.
#[component]
fn News() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let Facts { health, is_signed_out, .. } = expect_context();
    let alerts = remote.show(|state| state.alerts.iter().map(|it| it.text.clone()).collect::<Vec<_>>());
    let news = Memo::new(move |_| {
        let mut all = alerts.get()?;
        if remote.is_away.get() {
            all.insert(0, words::lost(remote.is_off.get()).into());
        }
        // There is no alert for all that Stav knows. One for something else does not hide it.
        if is_signed_out.get() {
            all.push(words::SIGNED_OUT.into());
        } else if health.get() == Health::Bad {
            all.push("Niečo nejde".into());
        }
        Some(all)
    });
    let is_well = move || news.with(|all| all.as_ref().is_none_or(Vec::is_empty));
    let first = move || news.get()?.into_iter().next();
    let more = move || {
        let count = news.with(|all| all.as_ref().map_or(0, Vec::len));
        (count > 1).then(|| view! { <b>{format!("+{}", count - 1)}</b> })
    };
    // It stays the same link, so whoever is at it with the keyboard stays there.
    view! {
        <div class="news" role="alert">
            <a
                href="#stav"
                class=move || if is_well() { "all-well" } else { "alert" }
                title=move || news.get().map(|all| all.join("\n"))
                hidden=move || is_well() && (news.with(Option::is_none) || health.get() != Health::Well)
            >
                <i class="dot" class:bad=move || !is_well()></i>
                <span>{move || first().unwrap_or_else(|| "Všetko ide".into())}</span>
                {more}
            </a>
        </div>
    }
}

/// Now, in ms since 1970 by the clock of the server: that of a phone can be wrong. How wrong it is, is known a moment
/// after the page has begun, and whoever follows this hears of it.
fn now_ms(remote: Streamer) -> u64 {
    (js_sys::Date::now() - remote.ahead.get()) as u64
}

/// The time since the page was opened, which goes on when somebody sets the clock.
fn steady_ms() -> u64 {
    window().performance().map_or(0.0, |it| it.now()) as u64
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
