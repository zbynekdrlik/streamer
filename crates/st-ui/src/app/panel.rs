//! The figures under the keys.

use leptos::prelude::*;

use super::state::{Facts, Panel as All};
use crate::panel::{Graph, HIGH, LIMIT, Line, WIDE};

#[component]
pub fn Panel() -> impl IntoView {
    let All { time, encoding, comes, goes, computer, is_old } = expect_context::<Facts>().panel;
    view! {
        <section class="panel" aria-label="Štatistiky">
            <Tile name="Čas výroby obrazu" graph=time is_old/>
            <Tile name="Kódovanie" graph=encoding is_old/>
            <Lines name="Zo strihu" lines=comes/>
            <Lines name="Von zo streamera" lines=goes/>
            <Lines name="Počítač" lines=computer/>
        </section>
    }
}

/// A number with the graph of the last minute.
#[component]
pub fn Tile(name: &'static str, graph: Memo<Option<Graph>>, is_old: Memo<bool>) -> impl IntoView {
    let is_there = Memo::new(move |_| graph.with(Option::is_some));
    let of = move |said: fn(&Graph) -> String| graph.with(|it| it.as_ref().map(said));
    let tone = move || graph.with(|it| it.as_ref().map_or("", |it| it.tone.class()));
    let bars = move || {
        let bars = graph.with(|it| it.as_ref().map(|it| it.bars.clone())).unwrap_or_default();
        bars.into_iter().map(|(tone, path)| view! { <path class=tone.class() d=path/> }).collect_view()
    };
    view! {
        <section class="tile" class:old=is_old aria-label=name>
            <h2>{name}<small>"posledná minúta"</small></h2>
            <Show when=move || is_there.get() fallback=|| view! { <p class="figure">"–"</p> }>
                <p class="figure">
                    <b class=tone>{move || of(|it| it.value.clone())}</b>
                    {move || of(|it| it.unit.into())}
                    <small>{move || of(|it| it.limit.clone())}</small>
                </p>
                // Read out it would be many numbers that never stand still.
                <svg viewBox=format!("0 0 {WIDE} {HIGH}") preserveAspectRatio="none" aria-hidden="true">
                    {bars}
                    <path class="limit" d=format!("M0 {LIMIT}h{WIDE}")/>
                </svg>
                <p class="foot-note" class:bad=move || graph.with(|it| it.as_ref().is_some_and(|it| it.is_bad))>
                    {move || of(|it| it.foot.clone())}
                </p>
            </Show>
        </section>
    }
}

#[component]
fn Lines(name: &'static str, lines: Memo<Vec<Line>>) -> impl IntoView {
    let names = Memo::new(move |_| lines.with(|all| all.iter().map(|it| it.name).collect::<Vec<_>>()));
    let one = move |name: &'static str| {
        let of = move |all: &Vec<Line>| all.iter().find(|it| it.name == name).cloned();
        let line = Memo::new(move |_| lines.with(of).unwrap_or_default());
        view! {
            <li class:old=move || line.with(|it| it.is_old)>
                <i class=move || line.with(|it| it.mood.class())></i>
                {name}
                <b>{move || line.get().says}</b>
            </li>
        }
    };
    view! {
        <section class="tile" aria-label=name>
            <h2>{name}</h2>
            <ul><For each=move || names.get() key=|name| *name children=one/></ul>
        </section>
    }
}
