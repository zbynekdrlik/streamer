//! How loud it is, and listening in this browser. When to play and to connect is decided in `wstack_listen::rules`.

use futures_util::future::{AbortHandle, Either, abortable, select};
use futures_util::{FutureExt, StreamExt};
use gloo_net::websocket::{Message, futures::WebSocket};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wstack_listen::play;
use wstack_listen::rules::{AGAIN_MS, Act, Listen, OPENING_MS, SILENT_MS, VOLUME, gain};

use super::Streamer;
use crate::control::Side;
use crate::words;

/// A connection of its own, beside the one with the state.
struct Line {
    socket: WebSocket,
    /// The server says something at least every second. Only a page that is behind does not hear it, and that one
    /// connects anew.
    most_ms: u32,
}

impl Line {
    fn open(path: &str) -> Option<Self> {
        let page = window().location();
        // A page of `https` may connect only to `wss`.
        let scheme = if page.protocol().ok()? == "https:" { "wss" } else { "ws" };
        let address = format!("{scheme}://{}/api/v1/{path}", page.host().ok()?);
        let socket = WebSocket::open(&address).ok()?;
        Some(Self { socket, most_ms: OPENING_MS })
    }

    /// None when it is over.
    async fn next(&mut self) -> Option<Message> {
        let next = select(self.socket.next(), TimeoutFuture::new(self.most_ms)).await;
        self.most_ms = SILENT_MS;
        match next {
            Either::Left((Some(Ok(message)), _)) => Some(message),
            _ => None,
        }
    }
}

/// How loud both are.
#[derive(Clone, Copy)]
pub struct Levels(RwSignal<st_api::Levels>);

impl Levels {
    /// It asks for them as long as whoever made it is there.
    pub fn start() -> Self {
        let levels = Self(RwSignal::default());
        let (follow, end) = abortable(levels.follow());
        spawn_local(follow.map(|_aborted| ()));
        on_cleanup(move || end.abort());
        levels
    }

    pub fn of(self, side: Side) -> Option<st_api::Level> {
        self.0.with(|levels| match side {
            Side::Preview => levels.preview,
            Side::Program => levels.program,
        })
    }

    async fn follow(self) {
        loop {
            if let Some(mut line) = Line::open("levels") {
                while let Some(message) = line.next().await {
                    if let Message::Text(text) = message
                        && let Ok(levels) = serde_json::from_str(&text)
                    {
                        self.0.set(levels);
                    }
                }
            }
            self.0.set(st_api::Levels::default());
            TimeoutFuture::new(AGAIN_MS).await;
        }
    }
}

/// What this browser sounds with.
#[derive(Clone, Copy)]
pub struct Hearing {
    rules: RwSignal<Listen>,
    side: RwSignal<Side>,
    /// How often a key was pressed.
    presses: RwSignal<u32>,
    connection: StoredValue<Option<AbortHandle>>,
    remote: Streamer,
}

impl Hearing {
    /// Nothing sounds yet. It ends with whoever made it.
    pub fn new() -> Self {
        let hearing = Self {
            rules: RwSignal::default(),
            side: RwSignal::new(Side::Program),
            presses: RwSignal::new(0),
            connection: StoredValue::default(),
            remote: expect_context(),
        };
        play::set_gain(gain(VOLUME));
        // A browser lets the page sound again only then.
        let touches = ["visibilitychange", "pointerup"]
            .map(|event| window_event_listener_untyped(event, |_| play::resume()));
        on_cleanup(move || {
            touches.into_iter().for_each(WindowListenerHandle::remove);
            hearing.act(vec![Act::Close, Act::Silence]);
        });
        // It is tried again and again, and told once for each press.
        let trouble = Memo::new(move |_| {
            (hearing.presses.get(), hearing.rules.with(|rules| words::unheard(rules.phase())))
        });
        Effect::new(move |_| {
            if let (_, Some(trouble)) = trouble.get() {
                hearing.remote.tell(trouble);
            }
        });
        hearing
    }

    /// Which of the two sounds.
    pub fn heard(self) -> Option<Side> {
        self.rules.with(Listen::is_on).then(|| self.side.get())
    }

    /// The time of this one that is heard now, in ms since 1970 by the clock of the pictures. Nothing while it does not
    /// sound.
    pub fn time(self, side: Side) -> Option<f64> {
        let sounds = self.rules.with_untracked(Listen::is_on) && self.side.get_untracked() == side;
        sounds.then(play::heard).flatten()
    }

    /// Nothing is in the way, as far as it is known.
    fn is_well(self) -> bool {
        self.rules.with(|rules| words::unheard(rules.phase()).is_none())
    }

    /// The key of the one that sounds ends it, and the other key changes to the other one.
    fn press(self, side: Side) {
        let is_other = self.side.get_untracked() != side;
        self.side.set(side);
        let acts = self.rules.try_update(|rules| match rules.is_on() && is_other {
            true => rules.again(),
            false => rules.press(play::can()),
        });
        self.act(acts.unwrap_or_default());
        self.presses.update(|presses| *presses += 1);
    }

    fn act(self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Play => play::start(),
                Act::Silence => play::stop(),
                Act::Open => self.open(),
                Act::OpenAgain(turn) => spawn_local(async move {
                    TimeoutFuture::new(AGAIN_MS).await;
                    // The page may show something else by now.
                    if self.rules.try_with_untracked(|rules| rules.is_due(turn)) == Some(true) {
                        self.open();
                    }
                }),
                Act::Close => {
                    if let Some(connection) = self.connection.get_value() {
                        connection.abort();
                    }
                }
            }
        }
    }

    fn open(self) {
        let (follow, connection) = abortable(self.follow());
        self.connection.set_value(Some(connection));
        spawn_local(async move {
            // Nobody wants it any more when it was aborted.
            if follow.await.is_ok() {
                let acts = self.rules.try_update(Listen::closed);
                self.act(acts.unwrap_or_default());
            }
        });
    }

    async fn follow(self) {
        let path = match self.side.get_untracked() {
            Side::Preview => "listen/preview",
            Side::Program => "listen/program",
        };
        let Some(mut line) = Line::open(path) else { return };
        while let Some(message) = line.next().await {
            if let Message::Bytes(packet) = &message {
                play::feed_timed(packet);
            }
            // Fifty come in a second, and the page is drawn again only when something is new.
            let mut acts = Vec::new();
            self.rules.maybe_update(|rules| {
                let before = rules.clone();
                rules.opened();
                match message {
                    Message::Bytes(_) => acts = rules.packet(play::player()),
                    Message::Text(why) => rules.told(why),
                }
                *rules != before
            });
            self.act(acts);
        }
    }
}

/// The key that has this browser sound with one of the two.
#[component]
pub fn ListenKey(side: Side) -> impl IntoView {
    let hearing = expect_context::<Hearing>();
    let is_on = Memo::new(move |_| hearing.heard() == Some(side));
    let says = move || match is_on.get() {
        true => view! { <Says side/> }.into_any(),
        false => view! { <b>"Počúvať"</b> }.into_any(),
    };
    view! {
        <button
            class="listen"
            class:silent=move || is_on.get() && !hearing.is_well()
            aria-pressed=move || is_on.get().to_string()
            aria-label=format!("Počúvať: {}", side.name())
            title="Počúvať v tomto prehliadači, vždy len jedno z dvoch"
            on:click=move |_| hearing.press(side)
        >
            <Headphones/>
            {says}
        </button>
    }
}

/// What is heard, or that it is not.
#[component]
fn Says(side: Side) -> impl IntoView {
    let hearing = expect_context::<Hearing>();
    let does = move || if hearing.is_well() { "Počúvaš " } else { "Nepočuť " };
    view! { <b><span>{does}</span>{side.within()}</b> }
}

#[component]
fn Headphones() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M4 15v-2.5a8 8 0 0 1 16 0V15"/>
            <path class="shells" d="M4 14h3.5v6H6a2 2 0 0 1-2-2zM20 14h-3.5v6H18a2 2 0 0 0 2-2z"/>
        </svg>
    }
}

/// What sounds, on the pages without the two pictures. A press ends it.
#[component]
pub fn Heard() -> impl IntoView {
    let hearing = expect_context::<Hearing>();
    let heard = Memo::new(move |_| hearing.heard());
    let key = move |side: Side| {
        view! {
            <button
                class="heard"
                class:silent=move || !hearing.is_well()
                aria-label=format!("Prestať počúvať: {}", side.name())
                title="Prestať počúvať"
                on:click=move |_| hearing.press(side)
            >
                <Headphones/>
                <Says side/>
            </button>
        }
    };
    move || heard.get().map(key)
}
