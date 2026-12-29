//! The live pictures: the two that count, and a small one in the key of each source. All of them are parts of one.

use std::time::Duration;

use leptos::html::Canvas;
use leptos::prelude::*;
use leptos::web_sys::HtmlCanvasElement;
use st_api::{Level, Part, SourceId, VIEW};
use wstack_look::Scale;
use wstack_look::page::Level as Bar;
use wstack_view::page::{Area, Player, Shown};

use super::Streamer;
use super::sound::{Hearing, Levels, ListenKey};
use crate::control::{self as rules, Side};
use crate::words;

const PICTURE: &str = "/api/v1/view";
/// The picture usually comes sooner. After this it is said that it does not.
const LONG: Duration = Duration::from_secs(6);

/// Where the pictures are drawn, and how it goes with them.
#[derive(Clone, Copy)]
struct Screens {
    preview: NodeRef<Canvas>,
    program: NodeRef<Canvas>,
    sources: [NodeRef<Canvas>; SourceId::ALL.len()],
    shown: RwSignal<Shown>,
}

impl Screens {
    fn new() -> Self {
        let sources = SourceId::ALL.map(|_| NodeRef::new());
        Self { preview: NodeRef::new(), program: NodeRef::new(), sources, shown: RwSignal::default() }
    }

    /// All of them with what they show, as soon as they are on the page.
    fn all(self) -> Option<Vec<(HtmlCanvasElement, Area)>> {
        let small = SourceId::ALL.into_iter().filter_map(Part::of).zip(self.sources);
        let both = [(Part::PREVIEW, self.preview), (Part::PROGRAM, self.program)];
        both.into_iter().chain(small).map(|(part, canvas)| Some((canvas.get()?, area(part)))).collect()
    }

    fn is_live(self) -> bool {
        self.shown.with(|shown| shown.stream.is_some() && shown.why.is_none())
    }
}

fn area(part: Part) -> Area {
    let [width, height] = [VIEW.0, VIEW.1].map(f64::from);
    let [left, right] = [part.left, part.width].map(|it| f64::from(it) / width);
    let [top, bottom] = [part.top, part.height].map(|it| f64::from(it) / height);
    Area { left, top, width: right, height: bottom }
}

/// The preview and the program, and what is under them.
#[component]
pub fn Films(children: Children) -> impl IntoView {
    let screens = Screens::new();
    provide_context(screens);
    provide_context(Levels::start());
    provide_context(Hearing::new());
    let player = StoredValue::new_local(None);
    Effect::new(move |_| {
        if let Some(all) = screens.all() {
            let tell = move |now: &Shown| screens.shown.set(now.clone());
            player.set_value(Some(Player::of(all, PICTURE, tell)));
        }
    });
    // It has to be a good while without one: the picture takes a moment.
    let is_long = RwSignal::new(false);
    let is_seen = move || !document().hidden();
    let seen = RwSignal::new(is_seen());
    let turns = window_event_listener_untyped("visibilitychange", move |_| seen.set(is_seen()));
    on_cleanup(move || turns.remove());
    // A page that nobody sees lets go of it.
    let comes = Memo::new(move |_| seen.get() && !screens.is_live());
    Effect::new(move |before: Option<Option<TimeoutHandle>>| {
        if let Some(before) = before.flatten() {
            before.clear();
        }
        is_long.set(false);
        // The page may be gone by then.
        let late = move || {
            is_long.try_set(true);
        };
        comes.get().then(|| set_timeout_with_handle(late, LONG)).and_then(Result::ok)
    });
    let why = Memo::new(move |_| {
        screens.shown.with(|shown| words::no_picture(shown.why?, &shown.detail, is_long.get()))
    });
    view! {
        <main class="cut">
            <Film side=Side::Preview canvas=screens.preview why/>
            <Film side=Side::Program canvas=screens.program why/>
            {children()}
        </main>
    }
}

/// One of the two, with its meter.
#[component]
fn Film(side: Side, canvas: NodeRef<Canvas>, why: Memo<Option<String>>) -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let screens = expect_context::<Screens>();
    let film = remote.show(move |state| rules::film(state, side));
    let name = move || film.get().map(|film| film.name);
    // What is wrong with the broadcast comes before what is wrong with this page.
    let gone = move || film.get().and_then(|film| film.trouble).map(String::from).or_else(|| why.get());
    let class = match side {
        Side::Preview => "film of-preview",
        Side::Program => "film of-program",
    };
    view! {
        <section class=class class:live=move || screens.is_live() aria-label=side.name()>
            <canvas node_ref=canvas aria-hidden="true"></canvas>
            <h2 class="tag">{side.name().to_uppercase()}<b>{name}</b></h2>
            <p class="stands-for" aria-hidden="true">{name}</p>
            {move || gone().map(|gone| view! { <p class="gone" role="note">{gone}</p> })}
            <Meter side/>
            <ListenKey side/>
        </section>
    }
}

/// The small picture of a source.
#[component]
pub fn Picture(source: SourceId) -> impl IntoView {
    let screens = expect_context::<Screens>();
    let place = SourceId::ALL.iter().position(|it| *it == source)?;
    Some(view! {
        <span class="small" class:live=move || screens.is_live() aria-hidden="true">
            <canvas node_ref=screens.sources[place]></canvas>
        </span>
    })
}

const WHOLE: Scale = Scale::even(Level::BOTTOM_DB, 0.0);
/// From where on it is yellow, and from where red, as in vswitcher.
const ZONES: (f64, f64) = (-18.0, -3.0);

/// How loud it is.
#[component]
fn Meter(side: Side) -> impl IntoView {
    let levels = expect_context::<Levels>();
    let bar = move |n: usize| {
        let value = Signal::derive(move || levels.of(side).map_or(Level::BOTTOM_DB, |it| it.peak_db[n]));
        view! { <Bar scale=WHOLE value zones=ZONES top=true/> }
    };
    let lines = (0..=6).map(|n| {
        let place = format!("top: {:.2}%", f64::from(n) * 100.0 / 6.0);
        view! { <i style=place>{n * 10}</i> }
    });
    // Read out it would be a number that never stands still.
    view! {
        <div class="meter" class:off=move || levels.of(side).is_none()>
            <div class="scale" aria-hidden="true">{lines.collect_view()}</div>
            {bar(0)}
            {bar(1)}
            <p class="lufs" role="img" aria-label="Hlasitosť">
                <span>{move || words::lufs(levels.of(side).and_then(|it| it.lufs))}</span>
                <small>"LUFS"</small>
            </p>
        </div>
    }
}
