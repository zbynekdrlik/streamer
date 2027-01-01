//! The live pictures: the two that count, and a small one in the key of each source. What goes out is a film of its own,
//! because it comes back from restreamer. All others are parts of another one.

use std::time::Duration;

use leptos::html::Canvas;
use leptos::prelude::*;
use st_api::{Level, Part, SourceId, VIEW};
use wstack_look::Scale;
use wstack_look::page::Level as Bar;
use wstack_view::page::{Area, Player, Shown};
use wstack_view::rules::Why;

use super::Streamer;
use super::sound::{Hearing, Levels, ListenKey};
use crate::control::{self as rules, Side};
use crate::words;

/// The picture usually comes sooner. After this it is said that it does not.
const LONG: Duration = Duration::from_secs(6);

/// Why there is no picture: what is known of it, and whether it lasts.
type Words = fn(Why, &str, bool) -> Option<String>;

/// A film on the page with all its canvases, and how it goes with it.
#[derive(Clone, Copy)]
pub struct Live {
    path: &'static str,
    /// Whose sound belongs to it.
    side: Side,
    words: Words,
    canvases: StoredValue<Vec<(Area, NodeRef<Canvas>)>>,
    shown: RwSignal<Shown>,
}

impl Live {
    fn new(path: &'static str, side: Side, words: Words) -> Self {
        Self { path, side, words, canvases: StoredValue::default(), shown: RwSignal::default() }
    }

    /// The preview and the sources.
    pub fn sources() -> Self {
        Self::new("/api/v1/view", Side::Preview, words::no_picture)
    }

    /// What goes out.
    fn output() -> Self {
        Self::new("/api/v1/view/program", Side::Program, words::no_output)
    }

    fn part(self, part: Area) -> NodeRef<Canvas> {
        let canvas = NodeRef::new();
        self.canvases.update_value(|all| all.push((part, canvas)));
        canvas
    }

    /// The small picture of a source goes there.
    pub fn canvas(self, source: SourceId) -> NodeRef<Canvas> {
        Part::of(source).map(|part| self.part(area(part))).unwrap_or_default()
    }

    /// It begins when all of them are on the page, and ends with the page.
    pub fn start(self) {
        let player = StoredValue::new_local(None);
        let hearing = expect_context::<Hearing>();
        Effect::new(move |_| {
            let canvas = |(part, canvas): &(Area, NodeRef<Canvas>)| Some((canvas.get()?, *part));
            let all = self.canvases.with_value(|all| all.iter().map(canvas).collect::<Option<Vec<_>>>());
            if let Some(all) = all {
                let tell = move |now: &Shown| self.shown.set(now.clone());
                let film = Player::of(all, self.path, tell);
                // A picture waits for its sound, so that one sees whether the lips fit.
                film.follows(move || hearing.time(self.side));
                player.set_value(Some(film));
            }
        });
    }

    fn is_live(self) -> bool {
        self.shown.with(|shown| shown.stream.is_some() && shown.why.is_none())
    }

    /// Why nothing is seen, once that is known or lasts.
    pub fn why(self) -> Memo<Option<String>> {
        // It has to be a good while without one: the picture takes a moment.
        let is_long = RwSignal::new(false);
        let is_seen = move || !document().hidden();
        let seen = RwSignal::new(is_seen());
        let turns = window_event_listener_untyped("visibilitychange", move |_| seen.set(is_seen()));
        on_cleanup(move || turns.remove());
        // A page that nobody sees lets go of it.
        let comes = Memo::new(move |_| seen.get() && !self.is_live());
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
        Memo::new(move |_| self.shown.with(|shown| (self.words)(shown.why?, &shown.detail, is_long.get())))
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
    let (live, output) = (Live::sources(), Live::output());
    let (preview, program) = (live.part(area(Part::PREVIEW)), output.part(Area::WHOLE));
    provide_context(live);
    provide_context(Levels::start());
    let large = Large::new();
    // Those who are inside have theirs by then.
    let children = children();
    live.start();
    output.start();
    view! {
        <main class="cut">
            <Film side=Side::Preview canvas=preview live large/>
            <Film side=Side::Program canvas=program live=output large/>
            {children}
        </main>
    }
}

/// Which of the two is as large as the screen. The whole page goes there and the picture lies over it, so that a notice
/// is seen then too. An iPhone lets no page do that, and there the picture is as large as the window.
#[derive(Clone, Copy)]
struct Large(RwSignal<Option<Side>>);

impl Large {
    fn new() -> Self {
        let this = Self(RwSignal::new(None));
        // The browser has a way out of its own, mostly the same key. And it takes its time for the way in: the picture
        // may be small again by then.
        let changes = window_event_listener_untyped("fullscreenchange", move |_| {
            if document().fullscreen_element().is_none() {
                this.0.set(None);
            } else if this.0.get_untracked().is_none() {
                whole_screen(false);
            }
        });
        let key = window_event_listener(leptos::ev::keydown, move |event| {
            if event.key() == "Escape" {
                this.show(None);
            }
        });
        on_cleanup(move || {
            changes.remove();
            key.remove();
            whole_screen(false);
        });
        this
    }

    fn is(self, side: Side) -> bool {
        self.0.get() == Some(side)
    }

    fn show(self, side: Option<Side>) {
        self.0.set(side);
        whole_screen(side.is_some());
    }
}

/// When the browser refuses it, the picture is as large as the window all the same.
fn whole_screen(is_wanted: bool) {
    let document = document();
    if document.fullscreen_element().is_some() == is_wanted {
        return;
    }
    if !is_wanted {
        document.exit_fullscreen();
    } else if let Some(page) = document.document_element() {
        let _ = page.request_fullscreen();
    }
}

/// The key in the corner of a picture.
#[component]
fn GrowKey(side: Side, large: Large) -> impl IntoView {
    let is_large = Memo::new(move |_| large.is(side));
    let does = move || if is_large.get() { "Zmenšiť" } else { "Zväčšiť" };
    let title = move || if is_large.get() { "Späť na malý obraz (Esc)" } else { "Na celú obrazovku" };
    let arrows = move || match is_large.get() {
        true => "M9.5 4v5.5H4M14.5 4v5.5H20M9.5 20v-5.5H4M14.5 20v-5.5H20",
        false => "M4 9.5V4h5.5M20 9.5V4h-5.5M4 14.5V20h5.5M20 14.5V20h-5.5",
    };
    view! {
        <button
            class="grow"
            aria-label=move || format!("{}: {}", does(), side.name())
            title=title
            on:click=move |_| large.show(side.grown(large.0.get_untracked()))
        >
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d=arrows/></svg>
        </button>
    }
}

/// One of the two, with its meter.
#[component]
fn Film(side: Side, canvas: NodeRef<Canvas>, live: Live, large: Large) -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let why = live.why();
    let film = remote.show(move |state| rules::film(state, side));
    let name = move || film.get().map(|film| film.name);
    // What is wrong with the broadcast comes before what is wrong with this page.
    let gone = move || film.get().and_then(|film| film.trouble).map(String::from).or_else(|| why.get());
    let class = match side {
        Side::Preview => "film of-preview",
        Side::Program => "film of-program",
    };
    view! {
        <section
            class=class
            class:live=move || live.is_live()
            class:large=move || large.is(side)
            aria-label=side.name()
        >
            <canvas node_ref=canvas aria-hidden="true"></canvas>
            <h2 class="tag">{side.name().to_uppercase()}<b>{name}</b></h2>
            <p class="stands-for" aria-hidden="true">{name}</p>
            {move || gone().map(|gone| view! { <p class="gone" role="note">{gone}</p> })}
            <Meter side/>
            <ListenKey side/>
            <GrowKey side large/>
        </section>
    }
}

/// A small picture, for which `live` has a part.
#[component]
pub fn Small(canvas: NodeRef<Canvas>, live: Live) -> impl IntoView {
    view! {
        <span class="small" class:live=move || live.is_live() aria-hidden="true">
            <canvas node_ref=canvas></canvas>
        </span>
    }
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
