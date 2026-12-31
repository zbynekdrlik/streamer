//! What comes and what goes out, and how the computer and its programs are.

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::DeserializeOwned;
use st_api::{Computer, Inputs, Outputs};
use wstack_state::page::{Silent, ask};

use super::panel::Tile;
use super::{Clock, Streamer, steady_ms};
use crate::control::Mood;
use crate::panel::{self, Graph, Line};
use crate::state::{self as rules, Fact, Health, Outage, Sent};
use crate::words::{self, Moment};

/// So often it is asked for, as long as somebody looks at the page.
const AGAIN_MS: u32 = 1000;
/// An answer comes in every second, or in every third one while something hangs. An older one is from before the device
/// slept.
const OLD_MS: f64 = 5000.0;

/// The last answer, which can be that there was none. It holds nothing until one has come.
struct Answer<T: 'static>(RwSignal<Option<(f64, Option<T>)>>);

impl<T> Clone for Answer<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Answer<T> {}

impl<T: DeserializeOwned + Send + Sync + 'static> Answer<T> {
    /// `hears` is told of each.
    fn follow(
        path: &'static str,
        is_signed_out: RwSignal<bool>,
        hears: impl Fn(Option<&T>) + 'static,
    ) -> Self {
        let answer = Self(RwSignal::new(None));
        spawn_local(async move {
            loop {
                if !document().hidden() {
                    // Unlike `get` it does not load the page anew when somebody has to sign in again, and somebody may cut a
                    // service here.
                    let it = ask(path).await;
                    match it {
                        Ok(_) => is_signed_out.set(false),
                        Err(Silent::SignedOut) => is_signed_out.set(true),
                        // Whether one has to sign in is as it was.
                        Err(Silent::Nothing) => {}
                    }
                    let it = it.ok();
                    hears(it.as_ref());
                    // The clock on the wall goes on while the device sleeps.
                    answer.0.set(Some((js_sys::Date::now(), it)));
                }
                TimeoutFuture::new(AGAIN_MS).await;
            }
        });
        answer
    }

    fn is_known(self) -> bool {
        self.0.with(Option::is_some)
    }

    /// What it says is so now.
    fn is_sure(self, clock: Clock) -> bool {
        self.0.with(|it| it.as_ref().is_some_and(|(_, it)| it.is_some())) && !self.is_old(clock)
    }

    fn with<U>(self, f: impl FnOnce(Option<&T>) -> U) -> U {
        self.0.with(|it| f(it.as_ref().and_then(|(_, it)| it.as_ref())))
    }

    /// Whoever follows this hears of it when it gets old.
    fn is_old(self, clock: Clock) -> bool {
        clock.ms();
        self.0.with(|it| it.as_ref().is_some_and(|(at, _)| js_sys::Date::now() - at > OLD_MS))
    }
}

/// All that is said under Stav. It is known also while somebody looks at another page.
#[derive(Clone, Copy)]
pub struct Facts {
    arrives: Memo<Vec<Fact>>,
    departs: Memo<Vec<Fact>>,
    computer: Memo<Vec<Fact>>,
    programs: Memo<Vec<Fact>>,
    encoding: Memo<Vec<Fact>>,
    pub panel: Panel,
    /// Since when the engine counts.
    since: Signal<String>,
    pub health: RwSignal<Health>,
    /// Cloudflare lets nothing new through, until the person has signed in again.
    pub is_signed_out: RwSignal<bool>,
}

/// What is said under the keys.
#[derive(Clone, Copy)]
pub struct Panel {
    pub time: Memo<Option<Graph>>,
    pub encoding: Memo<Option<Graph>>,
    pub comes: Memo<Vec<Line>>,
    pub goes: Memo<Vec<Line>>,
    pub computer: Memo<Vec<Line>>,
    /// What the engine says is from before the connection was lost or the device slept.
    pub is_old: Memo<bool>,
}

impl Facts {
    pub fn follow(remote: Streamer, clock: Clock, outage: RwSignal<Outage>) -> Self {
        let sent = RwSignal::new(Sent::default());
        let pauses = move |_| sent.update_untracked(Sent::pauses);
        window_event_listener_untyped("visibilitychange", pauses);
        let hears = move |outputs: Option<&Outputs>| {
            sent.update(|sent| sent.hears(outputs.cloned(), steady_ms()));
        };
        let is_signed_out = RwSignal::new(false);
        let inputs = Answer::<Inputs>::follow("/api/v1/inputs", is_signed_out, |_| ());
        let outputs = Answer::<Outputs>::follow("/api/v1/outputs", is_signed_out, hears);
        let of_computer = Answer::<Computer>::follow("/api/v1/computer", is_signed_out, |_| ());

        let at = move |ms| words::moment(moment(ms), moment(clock.ms()));
        let may_be_old = move |facts, is_old| if is_old { rules::old(facts) } else { facts };
        let arrives = Memo::new(move |_| {
            let missing_ms = outage.get().lasts_ms(clock.ms());
            let of = |state: &_| inputs.with(|inputs| rules::arrives(state, inputs, missing_ms));
            let facts = remote.state.with(|state| state.as_deref().filter(|_| inputs.is_known()).map(of));
            may_be_old(facts.unwrap_or_default(), remote.is_away.get() || inputs.is_old(clock))
        });
        let departs = Memo::new(move |_| {
            let of = |state: &_| sent.with(|sent| rules::departs(state, sent, clock.ms(), &at));
            let facts = remote.state.with(|state| state.as_deref().filter(|_| outputs.is_known()).map(of));
            may_be_old(facts.unwrap_or_default(), remote.is_away.get() || outputs.is_old(clock))
        });
        let computer = Memo::new(move |_| {
            if !of_computer.is_known() {
                return Vec::new();
            }
            let is_old = remote.is_away.get() || outputs.is_old(clock);
            let of = |state: Option<&_>| {
                outputs.with(|sent| of_computer.with(|it| rules::computer(state, sent, is_old, it)))
            };
            may_be_old(remote.state.with(|state| of(state.as_deref())), of_computer.is_old(clock))
        });
        let programs = Memo::new(move |_| {
            let facts = of_computer.is_known().then(|| of_computer.with(|it| rules::programs(it, &at)));
            may_be_old(facts.unwrap_or_default(), of_computer.is_old(clock))
        });
        let encoding = Memo::new(move |_| {
            let facts = outputs.is_known().then(|| outputs.with(rules::encoding));
            may_be_old(facts.unwrap_or_default(), remote.is_away.get() || outputs.is_old(clock))
        });
        let panel = Panel {
            time: Memo::new(move |_| outputs.with(|it| panel::time(it, &at))),
            encoding: Memo::new(move |_| outputs.with(panel::encoding)),
            comes: Memo::new(move |_| arrives.with(|facts| inputs.with(|it| panel::comes(facts, it)))),
            goes: Memo::new(move |_| departs.with(|facts| panel::goes(facts))),
            computer: Memo::new(move |_| computer.with(|facts| panel::computer(facts))),
            is_old: Memo::new(move |_| remote.is_away.get() || outputs.is_old(clock)),
        };
        let since = Signal::derive(move || {
            let since = inputs.with(|it| it.map(|it| it.since_ms));
            since.map(|since| words::since_start(&at(since))).unwrap_or_default()
        });

        let health = RwSignal::new(Health::default());
        let is_ill = |facts: Memo<Vec<Fact>>| facts.with(|all| all.iter().any(Fact::is_news));
        Effect::new(move |_| {
            clock.ms();
            let is_ill = [arrives, departs, computer, programs].into_iter().any(is_ill);
            let is_sure = inputs.is_sure(clock) && outputs.is_sure(clock) && of_computer.is_sure(clock);
            let is_bad = (is_ill || is_sure).then_some(is_ill);
            let new = health.get_untracked().sees(is_bad, steady_ms());
            if new != health.get_untracked() {
                health.set(new);
            }
        });
        Self { arrives, departs, computer, programs, encoding, panel, since, health, is_signed_out }
    }
}

#[component]
pub fn State() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let Facts { arrives, departs, computer, programs, encoding, panel, since, .. } = expect_context();
    let box_name = remote.show(|state| state.box_name.clone());
    let box_name = Signal::derive(move || box_name.get().unwrap_or_default());
    let version = move || remote.server.get().map(|it| format!("verzia {}", it.version)).unwrap_or_default();
    view! {
        <main class="plain">
            <Tile name="Čas výroby obrazu" graph=panel.time is_old=panel.is_old/>
            <Tile name="Dátový tok obrazu" graph=panel.encoding is_old=panel.is_old/>
            <Group name="Prichádza" about=since facts=arrives/>
            <Group name="Odchádza" facts=departs/>
            <Group name="Počítač" about=box_name facts=computer/>
            <Group name="Kódovanie" about=Signal::stored("vysielanie aj záznam".into()) facts=encoding/>
            <Group name="Programy" about=Signal::derive(version) facts=programs/>
        </main>
    }
}

/// By the clock on the wall where the page is.
fn moment(ms: u64) -> Moment {
    let at = js_sys::Date::new(&(ms as f64).into());
    Moment { day: at.get_date(), month: at.get_month() + 1, hours: at.get_hours(), minutes: at.get_minutes() }
}

/// Lines that belong together. Without any there is nothing.
#[component]
fn Group(
    name: &'static str,
    #[prop(optional)] about: Signal<String>,
    facts: Memo<Vec<Fact>>,
) -> impl IntoView {
    let names = Memo::new(move |_| facts.with(|all| all.iter().map(|it| it.name).collect::<Vec<_>>()));
    let line = move |name: &'static str| {
        let of = move |all: &Vec<Fact>| all.iter().find(|it| it.name == name).cloned();
        let fact = Memo::new(move |_| facts.with(of).unwrap_or_default());
        let is_bad = move || fact.with(|it| it.mood == Mood::Bad);
        let marks = move || if is_bad() { "Pozor" } else { "" };
        view! {
            <li class="fact" class:bad=is_bad class:old=move || fact.with(|it| it.is_old)>
                <i class=move || fact.with(|it| it.mood.class()) role="img" aria-label=marks></i>
                <b>{name}<small>{move || fact.get().about}</small></b>
                <span>{move || fact.get().says}<small>{move || fact.get().more}</small></span>
            </li>
        }
    };
    view! {
        <section class="group" aria-label=name hidden=move || names.with(Vec::is_empty)>
            <h2>{name}<small>{about}</small></h2>
            <ul><For each=move || names.get() key=|name| *name children=line/></ul>
        </section>
    }
}
