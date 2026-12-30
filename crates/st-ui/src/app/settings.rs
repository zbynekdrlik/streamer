//! What can be set while streamer runs. Each field saves itself when somebody leaves it.

use std::time::Duration;

use leptos::ev::KeyboardEvent;
use leptos::html::Canvas;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::JsCast;
use leptos::web_sys::HtmlInputElement;
use st_api::{Command, ReloadArgs, SourceId};
use wstack_look::page::{How, Said};
use wstack_state::Outcome;

use super::Streamer;
use super::film::{Live, Small};
use crate::settings::{self as rules, Field};

/// What came of the last change, beside the name of its group.
#[derive(Clone, Copy)]
struct Told {
    words: RwSignal<Option<&'static str>>,
    /// They stay while they fade away.
    is_seen: RwSignal<bool>,
    next: StoredValue<Option<TimeoutHandle>>,
}

/// So long it is there.
const TOLD: Duration = Duration::from_secs(2);
/// And so long it fades away, as the style says it.
const FADES: Duration = Duration::from_millis(300);

impl Told {
    fn new() -> Self {
        Self { words: RwSignal::new(None), is_seen: RwSignal::new(false), next: StoredValue::new(None) }
    }

    /// Whoever changed something may be on another page by now.
    fn say(self, words: &'static str) {
        self.words.try_set(Some(words));
        self.is_seen.try_set(true);
        self.after(TOLD, move || {
            self.is_seen.try_set(false);
            // A reader says the same words again only when they were gone.
            self.after(FADES, move || {
                self.words.try_set(None);
            });
        });
    }

    fn after(self, time: Duration, then: impl FnOnce() + 'static) {
        let new = set_timeout_with_handle(then, time).ok();
        if let Some(before) = self.next.try_update_value(|next| std::mem::replace(next, new)).flatten() {
            before.clear();
        }
    }
}

#[component]
pub fn Settings() -> impl IntoView {
    let live = Live::new();
    let [pages, cut, tape, sound] = [(); 4].map(|()| Told::new());
    let [pre, post] = [live.canvas(SourceId::Pre), live.canvas(SourceId::Post)];
    live.start();
    let why = live.why();
    view! {
        <main class="plain narrow">
            <Group name="Stránky" told=pages>
                <Page source=SourceId::Pre field=Field::Pre live why canvas=pre told=pages/>
                <Page source=SourceId::Post field=Field::Post live why canvas=post told=pages/>
            </Group>
            <Group name="Strih" told=cut>
                <Number name="Prelínačka trvá" field=Field::Fade told=cut/>
            </Group>
            <Group name="Záznam" told=tape>
                <Number
                    name="Po strihu na POST sa nahráva ešte"
                    about="začína sám, keď ide do vysielania PRO"
                    field=Field::Tail
                    told=tape
                />
                <Number name="Na disku ostane voľných" field=Field::Free told=tape/>
            </Group>
            <Group name="Obraz a zvuk" told=sound>
                <Number
                    name="Zvuk čaká na obraz"
                    about="keď je zvuk skôr ako pery, číslo sa zvýši"
                    field=Field::Sound
                    told=sound
                />
            </Group>
        </main>
    }
}

#[component]
fn Group(name: &'static str, told: Told, children: Children) -> impl IntoView {
    view! {
        <section class="group" aria-label=name>
            <h2>
                {name}
                <small class="told" class:seen=told.is_seen role="status">{told.words}</small>
            </h2>
            {children()}
        </section>
    }
}

/// PRE or POST, with what it shows now.
#[component]
fn Page(
    source: SourceId,
    field: Field,
    live: Live,
    /// Why nothing is seen of either.
    why: Memo<Option<String>>,
    canvas: NodeRef<Canvas>,
    told: Told,
) -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let trouble = remote.show(move |state| rules::trouble(state, source));
    let trouble = move || trouble.get().flatten().map(String::from).or_else(|| why.get());
    let address = remote.show(move |state| state.settings.as_ref().map(|it| field.shown(it)));
    let has_none = move || address.get().flatten().is_none_or(|it| it.is_empty());
    let reload = move |_| {
        // Safari does not take the focus from a field when a key is pressed, and its address is the one to load.
        leave(document().active_element());
        let answer = remote.ask(Command::Reload(ReloadArgs { source }));
        spawn_local(async move {
            if let Outcome::Done(_) = answer.await {
                told.say("načítava sa znova");
            }
        });
    };
    view! {
        <div class="set page-of" role="group" aria-label=source.name()>
            <Small canvas live/>
            <b>{source.name()}<small>{trouble}</small></b>
            <Input field name=Some(format!("Adresa {}", source.name())) told/>
            <button class="key" disabled=has_none on:click=reload>"Načítať znova"</button>
        </div>
    }
}

#[component]
fn Number(
    name: &'static str,
    #[prop(optional)] about: &'static str,
    field: Field,
    told: Told,
) -> impl IntoView {
    view! {
        <label class="set">
            <b>{name}<small>{about}</small></b>
            <span class="number"><Input field name=None told/><span>{field.unit()}</span></span>
        </label>
    }
}

/// It has a name of its own where it does not stand in a label.
#[component]
fn Input(field: Field, name: Option<String>, told: Told) -> impl IntoView {
    let remote = expect_context::<Streamer>();
    let said = expect_context::<RwSignal<Option<Said>>>();
    let settings = remote.show(|state| state.settings.clone());
    let settings = Memo::new(move |_| settings.get().flatten());
    let shown =
        Memo::new(move |_| settings.with(|it| it.as_ref().map(|it| field.shown(it))).unwrap_or_default());
    let text = RwSignal::new(String::new());
    // The number of the last letter that somebody typed and that is not saved yet. What others set meanwhile does not
    // take it away.
    let typed = StoredValue::new(None::<u32>);
    let letters = StoredValue::new(0_u32);
    Effect::new(move |_| {
        let shown = shown.get();
        if typed.get_value().is_none() {
            text.set(shown);
        }
    });
    let back = move || {
        typed.set_value(None);
        text.set(shown.get_untracked());
    };
    let save = move || {
        let Some(letter) = typed.get_value() else { return };
        // Also what is so already: another value can be on its way, and whoever is told that the settings were lost says
        // with it which ones are right.
        let args = match field.read(&text.get_untracked()) {
            Ok(args) => args,
            Err(why) => {
                said.set(Some(Said::new(How::Bad, why)));
                return back();
            }
        };
        let answer = remote.ask(Command::Settings(args));
        spawn_local(async move {
            let is_done = matches!(answer.await, Outcome::Done(_));
            // Nobody has typed on, and the page is still there.
            if typed.try_get_value().flatten() == Some(letter) {
                back();
            }
            if is_done {
                told.say("uložené");
            }
        });
    };
    let types = move |event| {
        letters.update_value(|it| *it = it.wrapping_add(1));
        typed.set_value(Some(letters.get_value()));
        text.set(event_target_value(&event));
    };
    let press = move |event: KeyboardEvent| {
        let key = event.key();
        if key == "Escape" {
            back();
        }
        if ["Enter", "Escape"].contains(&&key[..]) {
            leave(event.target());
        }
    };
    let keyboard = match field {
        Field::Pre | Field::Post => "url",
        Field::Fade | Field::Tail => "decimal",
        Field::Free | Field::Sound => "numeric",
    };
    view! {
        <input
            class="ws-field"
            aria-label=name
            inputmode=keyboard
            enterkeyhint="done"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            prop:value=text
            on:input=types
            on:keydown=press
            on:blur=move |event| {
                // Somebody goes to another window, perhaps for the rest of an address. The focus is here when they are back.
                let is_away = document().active_element().map(Into::into) == event.target();
                if !is_away {
                    save();
                }
            }
        />
    }
}

/// Whoever types there is done with it, and the keyboard of a phone goes away.
pub fn leave(field: Option<impl JsCast>) {
    if let Some(field) = field.and_then(|it| it.dyn_into::<HtmlInputElement>().ok()) {
        let _ = field.blur();
    }
}
