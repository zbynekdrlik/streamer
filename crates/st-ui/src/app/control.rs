//! The screen with which a service is cut.

use leptos::prelude::*;
use leptos::task::spawn_local;
use st_api::{Command, OnArgs, SourceId, Switch, TransitionKind};
use wstack_look::page::Dialog;

use super::film::{Films, Picture};
use super::{Clock, Streamer, now_ms};
use crate::control::{self as rules, Hand, Mood, Row, Side};
use crate::words;

#[component]
pub fn Control() -> impl IntoView {
    provide_context(StoredValue::new(Hand::default()));
    view! {
        <Films>
            <Sources/>
            <div class="right">
                <Takes/>
                <Lines/>
            </div>
        </Films>
    }
}

/// What can be put into the preview.
#[component]
fn Sources() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let hand = expect_context::<StoredValue<Hand>>();
    let keys = remote.show(rules::keys);
    let choose = move |source| {
        let Some((command, turn)) = hand.try_update_value(|hand| hand.choose(source)) else { return };
        let answer = remote.ask(command);
        spawn_local(async move {
            answer.await;
            hand.try_update_value(|hand| hand.is_heard(turn));
        });
    };
    let one = move |source: SourceId| {
        let key = Memo::new(move |_| keys.get()?.into_iter().find(|key| key.source == source));
        let side = move || key.get().and_then(|key| key.side);
        view! {
            <button
                class="source"
                hidden=move || key.get().is_none()
                class:in-preview=move || side() == Some(Side::Preview)
                class:in-program=move || side() == Some(Side::Program)
                on:click=move |_| choose(source)
            >
                <Picture source/>
                <span class="foot">
                    <b>{move || key.get().map(|key| key.name)}</b>
                    <em>{move || key.get().map(|key| key.note)}</em>
                </span>
            </button>
        }
    };
    view! {
        <div class="sources" role="group" aria-label="Do náhľadu">
            // The live picture has a place for each from the start, also for one that has no key now.
            {SourceId::ALL.map(one)}
        </div>
    }
}

/// The two keys that change what goes out.
#[component]
fn Takes() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let hand = expect_context::<StoredValue<Hand>>();
    let fade = remote.show(rules::fade);
    let fade = Memo::new(move |_| fade.get().flatten());
    let lasts = remote.show(|state| words::seconds(state.fade_ms));
    let take = move |kind| {
        move |_| {
            let change = |hand: &mut Hand| {
                remote
                    .state
                    .with_untracked(|state| hand.change(state.as_deref()?, kind, js_sys::Date::now() as u64))
            };
            if let Some(command) = hand.try_update_value(change).flatten() {
                remote.send(command);
            }
        }
    };
    let out = remote.show(|state| (state.program, rules::fade(state).is_some()));
    Effect::new(move |before: Option<Option<(SourceId, bool)>>| {
        let now = out.get();
        let is_change =
            |((was, faded), (is, fades)): ((SourceId, bool), (SourceId, bool))| was != is || faded && !fades;
        if before.flatten().zip(now).is_some_and(is_change) {
            hand.update_value(|hand| hand.sees_change(js_sys::Date::now() as u64));
        }
        now
    });
    let runs = move || {
        let fade = fade.get()?;
        let gone = fade.gone_ms(now_ms(remote));
        let time = format!("animation-duration: {}ms; animation-delay: -{gone}ms", fade.duration_ms);
        Some(view! { <i class="runs" style=time></i> })
    };
    view! {
        <div class="takes">
            <button
                class="take main"
                disabled=move || fade.get().is_some()
                on:click=take(TransitionKind::Fade)
            >
                {runs}
                <span>"Prelínačka"</span>
                <small>{lasts}</small>
            </button>
            <button class="take" on:click=take(TransitionKind::Cut)>"Strih"</button>
        </div>
    }
}

/// The broadcast and the recording.
#[component]
fn Lines() -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let clock = expect_context::<Clock>();
    let broadcast = remote.show(rules::broadcast);
    let recording = remote.show(|state| state.recording.clone());
    let recording = Memo::new(move |_| recording.get().map(|it| rules::recording(&it, clock.ms())));
    let asks = RwSignal::new(false);
    let turn = move |of: fn(OnArgs) -> Command, row: Memo<Option<Row>>| {
        if let Some(row) = row.get_untracked() {
            remote.send(of(rules::turned(&row)));
        }
    };
    let press = move |_| match broadcast.get_untracked() {
        Some(row) if row.is_on => asks.set(true),
        _ => turn(Command::Broadcast, broadcast),
    };
    let end = move |_| {
        asks.set(false);
        remote.send(Command::Broadcast(OnArgs { on: Switch::Set(false) }));
    };
    view! {
        <div class="lines">
            <Line name="Vysielanie" row=broadcast keys=("Začať", "Ukončiť") press/>
            <Line
                name="Záznam"
                row=recording
                keys=("Nahrávať", "Zastaviť")
                press=move |_| turn(Command::Recording, recording)
            />
        </div>
        <Dialog name="Ukončiť vysielanie?" open=asks close=move || asks.set(false) closes="Zavrieť" beside=true>
            <p>"Ľudia na YouTube a Facebooku prestanú vidieť obraz."</p>
            <div class="ws-foot">
                <button class="key" data-ws-first="" on:click=move |_| asks.set(false)>"Vysielať ďalej"</button>
                <button class="key end" on:click=end>"Ukončiť"</button>
            </div>
        </Dialog>
    }
}

#[component]
fn Line(
    name: &'static str,
    row: Memo<Option<Row>>,
    /// What the key says while it is off, and while it is on.
    keys: (&'static str, &'static str),
    press: impl Fn(leptos::ev::MouseEvent) + 'static,
) -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let clock = expect_context::<Clock>();
    // Without a connection nobody knows how it goes.
    let known = move || row.get().filter(|_| !remote.is_away.get());
    let mood = move || known().map_or(Mood::Off, |row| row.mood).class();
    let is_on = move || row.get().is_some_and(|row| row.is_on);
    let time = move || {
        let since = known()?.since_ms?;
        Some(words::length(clock.ms().saturating_sub(since)))
    };
    view! {
        <div class="line" role="group" aria-label=name>
            <i class=mood></i>
            <b>{name}</b>
            <span>{move || known().map(|row| row.says)}</span>
            <time>{time}</time>
            <button class="key" class:main=move || !is_on() on:click=press>
                {move || if is_on() { keys.1 } else { keys.0 }}
            </button>
        </div>
    }
}
