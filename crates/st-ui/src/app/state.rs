//! What comes and what goes out, and how the computer and its programs are.

use futures_util::FutureExt;
use futures_util::future::{abortable, join3};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use st_api::{Computer, Inputs};
use wstack_state::page::get;

use super::{Clock, Ill, Streamer, steady_ms};
use crate::control::Mood;
use crate::state::{self as rules, Fact, Outage, Sent};
use crate::words::{self, Moment};

/// So often it is asked for, as long as somebody looks at it.
const AGAIN_MS: u32 = 1000;

/// What is not in the state of streamer.
#[derive(Clone, Copy)]
struct Asked {
    /// Nothing can be said before the first answers.
    is_known: RwSignal<bool>,
    inputs: RwSignal<Option<Inputs>>,
    sent: RwSignal<Sent>,
    computer: RwSignal<Option<Computer>>,
}

impl Asked {
    /// It asks again and again as long as whoever made it is there.
    fn start() -> Self {
        let asked = Self {
            is_known: RwSignal::new(false),
            inputs: RwSignal::new(None),
            sent: RwSignal::default(),
            computer: RwSignal::new(None),
        };
        let (follow, end) = abortable(asked.follow());
        spawn_local(follow.map(|_aborted| ()));
        let pauses = move |_| asked.sent.update_untracked(Sent::pauses);
        let pauses = window_event_listener_untyped("visibilitychange", pauses);
        on_cleanup(move || {
            end.abort();
            pauses.remove();
        });
        asked
    }

    async fn follow(self) {
        loop {
            if !document().hidden() {
                let all = join3(get("/api/v1/inputs"), get("/api/v1/outputs"), get("/api/v1/computer"));
                let (inputs, outputs, computer) = all.await;
                self.inputs.set(inputs);
                self.sent.update(|sent| sent.hears(outputs, steady_ms()));
                self.computer.set(computer);
                self.is_known.set(true);
            }
            TimeoutFuture::new(AGAIN_MS).await;
        }
    }
}

#[component]
pub fn State() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let clock = expect_context::<Clock>();
    let outage = expect_context::<RwSignal<Outage>>();
    let asked = Asked::start();
    let at = move |ms| words::moment(moment(ms), moment(clock.ms()));
    // The programs are said also while the one that has the state does not run.
    let of_state = move |facts: &dyn Fn(&st_api::State) -> Vec<Fact>| {
        let is_known = asked.is_known.get();
        let facts = remote.state.with(|state| state.as_deref().filter(|_| is_known).map(facts));
        let facts = facts.unwrap_or_default();
        if remote.is_away.get() { rules::unsure(facts) } else { facts }
    };
    let arrives = Memo::new(move |_| {
        let missing_ms = outage.get().lasts_ms(clock.ms());
        asked.inputs.with(|inputs| of_state(&|state| rules::arrives(state, inputs.as_ref(), missing_ms)))
    });
    let departs = Memo::new(move |_| {
        asked.sent.with(|sent| of_state(&|state| rules::departs(state, sent, clock.ms(), &at)))
    });
    let computer = Memo::new(move |_| {
        let of = |state: &_| {
            asked.sent.with(|sent| asked.computer.with(|it| rules::computer(state, sent.now(), it.as_ref())))
        };
        of_state(&of)
    });
    let programs = Memo::new(move |_| {
        let programs = || asked.computer.with(|it| rules::programs(it.as_ref(), &at));
        asked.is_known.get().then(programs).unwrap_or_default()
    });
    let ill = expect_context::<Ill>().0;
    let is_bad = |facts: Memo<Vec<Fact>>| facts.with(|all| all.iter().any(|it| it.mood == Mood::Bad));
    Effect::new(move |_| ill.set([arrives, departs, computer, programs].into_iter().any(is_bad)));
    on_cleanup(move || ill.set(false));
    let since = Signal::derive(move || {
        let since = asked.inputs.with(|it| it.as_ref().map(|it| it.since_ms));
        since.map(|since| words::since_start(&at(since))).unwrap_or_default()
    });
    let box_name = remote.show(|state| state.box_name.clone());
    let box_name = Signal::derive(move || box_name.get().unwrap_or_default());
    let version = move || remote.server.get().map(|it| format!("verzia {}", it.version)).unwrap_or_default();
    view! {
        <main class="plain">
            <Group name="Prichádza" about=since facts=arrives/>
            <Group name="Odchádza" facts=departs/>
            <Group name="Počítač" about=box_name facts=computer/>
            <Group name="Programy" about=Signal::derive(version) facts=programs own=true/>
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
    /// It is known also without the state of streamer.
    #[prop(optional)]
    own: bool,
) -> impl IntoView {
    let names = Memo::new(move |_| facts.with(|all| all.iter().map(|it| it.name).collect::<Vec<_>>()));
    let line = move |name: &'static str| {
        let of = move |all: &Vec<Fact>| all.iter().find(|it| it.name == name).cloned();
        let fact = Memo::new(move |_| facts.with(of).unwrap_or_default());
        let is_bad = move || fact.with(|it| it.mood == Mood::Bad);
        let marks = move || if is_bad() { "Pozor" } else { "" };
        view! {
            <li class="fact" class:bad=is_bad>
                <i class=move || fact.with(|it| it.mood.class()) role="img" aria-label=marks></i>
                <b>{name}<small>{move || fact.get().about}</small></b>
                <span>{move || fact.get().says}<small>{move || fact.get().more}</small></span>
            </li>
        }
    };
    view! {
        <section class="group" class:own=own aria-label=name hidden=move || names.with(Vec::is_empty)>
            <h2>{name}<small>{about}</small></h2>
            <ul><For each=move || names.get() key=|name| *name children=line/></ul>
        </section>
    }
}
