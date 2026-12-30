use serde_json::{Value, json};
use st_api::{Settings, SettingsArgs, SourceId, State};
use st_ui::settings::Field::{self, Fade, Free, Post, Pre, Sound, Tail};
use st_ui::settings::{short, trouble};

use crate::control::{state, with_signal};

fn settings() -> Settings {
    Settings {
        fade_ms: 2000,
        pre: "http://a/pre".into(),
        post: "https://b/post".into(),
        tail_ms: 30_000,
        keep_free_gb: 50,
        sound_ms: 147,
    }
}

#[test]
fn each_is_shown_in_its_unit() {
    let shown = [Pre, Post, Fade, Tail, Free, Sound].map(|it| (it.shown(&settings()), it.unit()));
    let right = [
        ("http://a/pre", ""),
        ("https://b/post", ""),
        ("2,0", "s"),
        ("30", "s"),
        ("50", "GB"),
        ("147", "ms"),
    ];
    assert_eq!(shown.each_ref().map(|(shown, unit)| (&shown[..], *unit)), right);
    let seconds = |ms| Fade.shown(&Settings { fade_ms: ms, ..settings() });
    assert_eq!([0, 250, 1500, 1001].map(seconds), ["0,0", "0,25", "1,5", "1,001"]);
    assert_eq!(Tail.shown(&Settings { tail_ms: 1500, ..settings() }), "1,5");
}

fn read(field: Field, typed: &str) -> Result<Settings, String> {
    Ok(settings().with(&field.read(typed, &settings())?.unwrap_or_default()))
}

#[test]
fn what_somebody_types_is_understood() {
    let was = settings;
    assert_eq!(read(Fade, "1,5"), Ok(Settings { fade_ms: 1500, ..was() }));
    assert_eq!(read(Fade, " .25 "), Ok(Settings { fade_ms: 250, ..was() }));
    assert_eq!(read(Tail, "0"), Ok(Settings { tail_ms: 0, ..was() }));
    assert_eq!(read(Free, "7"), Ok(Settings { keep_free_gb: 7, ..was() }));
    assert_eq!(read(Sound, "363,6"), Ok(Settings { sound_ms: 364, ..was() }));
    assert_eq!(read(Pre, " http://c/ "), Ok(Settings { pre: "http://c/".into(), ..was() }));
    assert_eq!(
        read(Post, "presenter.lan/x"),
        Ok(Settings { post: "http://presenter.lan/x".into(), ..was() })
    );
    assert_eq!(read(Post, ""), Ok(Settings { post: String::new(), ..was() }));
    // Each asks for itself only, and only for what is another value.
    let one = SettingsArgs { sound_ms: Some(364), ..SettingsArgs::default() };
    assert_eq!(Sound.read("364", &was()), Ok(Some(one)));
    for (field, same) in [(Fade, "2"), (Tail, "30,0"), (Free, "50"), (Sound, "147"), (Post, "https://b/post")]
    {
        assert_eq!(field.read(same, &was()), Ok(None), "{same}");
    }
}

#[test]
fn what_cannot_be_is_refused_with_what_can() {
    let limits = [
        (Fade, "10", "10,1", "Zadaj číslo od 0 do 10 s."),
        (Tail, "600", "600,001", "Zadaj číslo od 0 do 600 s."),
        (Free, "10000", "10001", "Zadaj číslo od 1 do 10000 GB."),
        (Sound, "9000", "9001", "Zadaj číslo od 55 do 9000 ms."),
    ];
    for (field, most, more, words) in limits {
        assert!(read(field, most).is_ok(), "{field:?}");
        for wrong in [more, "-1", "", "dve", "1 2", "inf", "NaN"] {
            assert_eq!(read(field, wrong), Err(words.into()), "{field:?}: {wrong}");
        }
    }
    assert_eq!([read(Free, "0"), read(Sound, "54")].map(|it| it.is_err()), [true; 2]);
    assert_eq!([read(Free, "1"), read(Sound, "55")].map(|it| it.is_ok()), [true; 2]);
    for wrong in ["ftp://a/", "http://", "a b", "http://a b"] {
        let words = "Adresa stránky sa začína http:// alebo https:// a nemá v sebe medzery.";
        assert_eq!([read(Pre, wrong), read(Post, wrong)], [Err(words.into()), Err(words.into())], "{wrong}");
    }
}

#[test]
fn an_address_is_read_without_its_beginning() {
    assert_eq!(["https://a/b?c=d://e", "a", ""].map(short), ["a/b?c=d://e", "a", ""]);
}

#[test]
fn why_a_page_has_no_picture_is_said() {
    let with = |state: State, other: Settings| State { settings: Some(other), ..state };
    let pre = |signal: &str| trouble(&with(with_signal(0, signal, json!({})), settings()), SourceId::Pre);
    let gone = Some("neprichádza");
    assert_eq!(["ok", "late", "lost", "off", "newer"].map(pre), [None, None, gone, gone, None]);
    let post = with(with_signal(2, "lost", json!({})), settings());
    assert_eq!([SourceId::Pre, SourceId::Post].map(|it| trouble(&post, it)), [None, gone]);
    let empty = with(state(json!({})), Settings { post: String::new(), ..settings() });
    let black = Some("bez adresy je obraz čierny");
    assert_eq!([SourceId::Pre, SourceId::Post].map(|it| trouble(&empty, it)), [None, black]);
    // An older one does not say its settings.
    assert_eq!(trouble(&state(json!({"settings": Value::Null})), SourceId::Pre), None);
}
