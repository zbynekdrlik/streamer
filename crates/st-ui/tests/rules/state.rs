use serde_json::{Value, json};
use st_api::{Computer, Inputs, Outputs, Settings, State};
use st_ui::control::Mood::{self, Bad, Good, Off};
use st_ui::state::{Fact, Health, Outage, Sent, arrives, computer, departs, encoding, old, programs};

use crate::control::{NOW, state, with_signal};

/// Mood, name, about, says and more.
type Line<'a> = (Mood, &'a str, &'a str, &'a str, &'a str);

fn lines(facts: &[Fact]) -> Vec<Line<'_>> {
    facts.iter().map(|it| (it.mood, it.name, &it.about[..], &it.says[..], &it.more[..])).collect()
}

/// A time as its distance from the beginning of the test, in seconds.
pub(crate) fn at(ms: u64) -> String {
    format!("@{}", ms.abs_diff(NOW) / 1000)
}

pub(crate) fn inputs(other: Value) -> Inputs {
    let mut inputs = json!({
        "sinceMs": NOW,
        "picture": {
            "from": "strih-snv", "way": "jpeg-xs", "signal": "ok", "received": 9, "lost": 0,
            "shown": 9, "repeated": 0, "dropped": 0, "offClock": 0, "latencyMs": 893,
        },
        "sound": {"signal": "ok", "delayMs": 147, "packets": 9, "lost": 0, "gaps": 0, "underruns": 0},
    });
    for (of, fields) in other.as_object().unwrap() {
        inputs[of].as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    }
    serde_json::from_value(inputs).unwrap()
}

const SOUND: Line = (Good, "Zvuk", "z Dante, v programe spolu s obrazom", "ide", "nič sa nestratilo");
const PRE: Line = (Good, "Stránka PRE", "", "ide", "");
const POST: Line = (Good, "Stránka POST", "", "ide", "");

#[test]
fn what_comes_is_said_with_what_was_lost() {
    let all = arrives(&state(json!({})), Some(&inputs(json!({}))), None);
    let picture = (Good, "Obraz zo strihu", "strih-snv, oneskorenie 0,9 s", "ide", "nič sa nestratilo");
    assert_eq!(lines(&all), [picture, SOUND, PRE, POST]);

    let some = inputs(json!({"picture": {"lost": 3, "latencyMs": null}, "sound": {"lost": 480}}));
    let all = arrives(&state(json!({})), Some(&some), None);
    assert_eq!(lines(&all)[0], (Good, "Obraz zo strihu", "strih-snv", "ide", "chýbali 3 obrazy"));
    assert_eq!(lines(&all)[1].4, "chýbalo 10 ms zvuku");

    // The engine does not answer, or does not count it.
    let nothing: Inputs = serde_json::from_value(json!({"sinceMs": NOW})).unwrap();
    for inputs in [None, Some(&nothing)] {
        let all = arrives(&state(json!({})), inputs, None);
        assert_eq!(lines(&all)[0], (Good, "Obraz zo strihu", "", "ide", ""), "the state knows that");
        assert_eq!(lines(&all)[1], (Off, "Zvuk", SOUND.2, "nedá sa zistiť", ""));
    }
}

#[test]
fn what_does_not_come_is_seen_at_once() {
    let there = inputs(json!({"picture": {"lost": 3}}));
    let picture = |state: &State, missing| {
        let all = arrives(state, Some(&there), missing);
        let (mood, _, about, says, more) = lines(&all)[0];
        (mood, about.to_owned(), says.to_owned(), more.to_owned())
    };
    let line =
        |about: &str, says: &str, more: &str| (Bad, about.to_owned(), says.to_owned(), more.to_owned());
    let on_air = "v programe stojí posledný obraz, zvuk ide ďalej";
    let lost = with_signal(1, "lost", json!({}));
    assert_eq!(picture(&lost, Some(4200)), line(on_air, "neprichádza", "už 4 s"));
    assert_eq!(picture(&lost, None), line(on_air, "neprichádza", ""), "nobody knows since when");
    // The strih itself is away, or it was not there since the start.
    let about = |state: &State, inputs: Option<&Inputs>| arrives(state, inputs, None)[0].about.clone();
    let silent = inputs(json!({"sound": {"signal": "lost"}}));
    let off = with_signal(1, "off", json!({}));
    for inputs in [Some(&silent), None] {
        assert_eq!(about(&lost, inputs), "v programe stojí posledný obraz");
        assert_eq!(about(&off, inputs), "v programe je čierny obraz");
    }
    assert_eq!(about(&off, Some(&there)), "v programe je čierny obraz, zvuk ide ďalej");
    let from = "strih-snv, oneskorenie 0,9 s";
    let elsewhere = with_signal(1, "off", json!({"program": "pre"}));
    assert_eq!(picture(&elsewhere, Some(65_000)), line(from, "neprichádza", "už 1 min"));
    let late = with_signal(1, "late", json!({}));
    assert_eq!(picture(&late, None), line(from, "mešká", "chýbali 3 obrazy"));

    // It works and has nothing to send, so it sends black.
    let black = inputs(json!({"picture": {"hasSignal": false}}));
    for signal in ["ok", "late"] {
        let all = arrives(&with_signal(1, signal, json!({})), Some(&black), None);
        let right = (Bad, "Obraz zo strihu", "strih-snv nemá obraz", "je čierny", "nič sa nestratilo");
        assert_eq!(lines(&all)[0], right);
    }
    assert_eq!(arrives(&lost, Some(&black), None)[0].says, "neprichádza");

    let all = arrives(&with_signal(2, "lost", json!({})), Some(&there), None);
    assert_eq!(lines(&all)[3], (Bad, "Stránka POST", "", "neprichádza", ""));
    let sound = inputs(json!({"sound": {"signal": "lost", "lost": 72_000}}));
    let all = arrives(&state(json!({})), Some(&sound), None);
    assert_eq!(lines(&all)[1], (Bad, "Zvuk", SOUND.2, "neprichádza", "chýbalo 1,5 s zvuku"));
}

#[test]
fn a_page_is_said_with_its_address() {
    let settings = Settings { pre: "http://a/pre".into(), post: "https://b".into(), ..Settings::default() };
    let all = arrives(&State { settings: Some(settings), ..state(json!({})) }, None, None);
    let right = [(Good, "Stránka PRE", "a/pre", "ide", ""), (Good, "Stránka POST", "b", "ide", "")];
    assert_eq!(lines(&all)[2..], right);
}

/// Whoever watches has not seen them either.
#[test]
fn a_picture_that_came_too_late_is_missing_too() {
    let more = |picture: Value| {
        let there = inputs(json!({"picture": picture}));
        arrives(&state(json!({})), Some(&there), None)[0].more.clone()
    };
    assert_eq!(more(json!({"lost": 1, "dropped": 7, "surplus": 4})), "chýbali 4 obrazy");
    assert_eq!(more(json!({"dropped": 7, "surplus": 7, "hasSignal": true})), "nič sa nestratilo");
    assert_eq!(more(json!({"dropped": 7})), "nič sa nestratilo", "nobody knows whether they were needed");
    assert_eq!(more(json!({"lost": null, "dropped": 7, "surplus": 0})), "");
}

/// It is silence for whoever listens, also when all of it came in the end.
#[test]
fn sound_that_comes_too_late_is_not_called_well() {
    let sound = |lost: u64| {
        let there = inputs(json!({"sound": {"signal": "late", "lost": lost}}));
        let all = arrives(&state(json!({})), Some(&there), None);
        let (mood, _, _, says, more) = lines(&all)[1];
        (mood, says.to_owned(), more.to_owned())
    };
    // What was lost in the morning is not why it is silent now.
    for lost in [0, 48] {
        assert_eq!(sound(lost), (Bad, "vypadáva".into(), "prichádza neskoro".into()));
    }
    let more = |sound: Value| {
        let there = inputs(json!({"sound": sound}));
        arrives(&state(json!({})), Some(&there), None)[1].more.clone()
    };
    assert_eq!(more(json!({"signal": "off"})), "", "it has not come since the start");
    assert_eq!(more(json!({"underruns": 2})), "2 výpadky", "it was late and is there again");
    assert_eq!(more(json!({"underruns": 2, "lost": 96})), "chýbalo 2 ms zvuku, 2 výpadky");
}

#[test]
fn without_a_connection_nobody_knows_how_it_goes() {
    let live = state(json!({"broadcast": {"on": true, "state": "live"}}));
    let before = departs(&live, &sent(json!({"ndi": null})), NOW, &at);
    assert_eq!([before[0].mood, before[2].mood], [Good, Bad]);
    let after = old(before.clone());
    assert!(after.iter().all(|it| it.mood == Off && it.is_old));
    assert!(!before.iter().any(|it| it.is_old));
    let words = |all: &[Fact]| all.iter().map(|it| it.says.clone()).collect::<Vec<_>>();
    assert_eq!(words(&after), words(&before));
}

#[test]
fn what_is_over_in_a_moment_is_no_trouble() {
    let mut health = Health::default();
    let mut seen = |is_bad, now_ms| {
        health = health.sees(is_bad, now_ms);
        health
    };
    let (well, bad) = (Some(false), Some(true));
    assert_eq!(seen(well, 0), Health::Well);
    assert_eq!(seen(bad, 1000), Health::Ill(1000));
    assert_eq!(seen(bad, 5999), Health::Ill(1000));
    assert_eq!(seen(well, 6000), Health::Well);
    assert_eq!(seen(bad, 7000), Health::Ill(7000));
    assert_eq!(seen(bad, 12_000), Health::Bad);
    assert_eq!(seen(bad, 12_001), Health::Bad);
    assert_eq!(seen(well, 12_002), Health::Well);
}

/// Nothing is well by that, and what was wrong still is.
#[test]
fn what_nobody_knows_is_not_called_well() {
    assert_eq!(Health::default(), Health::Unknown);
    for (before, after) in [
        (Health::Unknown, Health::Unknown),
        (Health::Well, Health::Unknown),
        (Health::Ill(1000), Health::Ill(1000)),
        (Health::Bad, Health::Bad),
    ] {
        assert_eq!(before.sees(None, 9000), after);
    }
    assert_eq!(Health::Unknown.sees(Some(true), 9000), Health::Ill(9000));
}

/// Somebody wanted none. The bar would never say again that all is well.
#[test]
fn a_page_that_nobody_wants_is_no_trouble() {
    let settings =
        json!({"fadeMs": 1, "pre": "", "post": "http://a/", "tailMs": 1, "keepFreeGb": 1, "soundMs": 65});
    for signal in ["off", "lost", "ok"] {
        let pre = arrives(&with_signal(0, signal, json!({"settings": settings})), None, None).remove(2);
        assert_eq!((pre.mood, pre.says.as_str(), pre.about.as_str()), (Off, "bez adresy", ""), "{signal}");
        assert!(!pre.is_news());
    }
    let post = arrives(&with_signal(2, "off", json!({"settings": settings})), None, None).remove(3);
    assert_eq!((post.mood, post.says.as_str(), post.is_news()), (Bad, "neprichádza", true));
}

/// The bar has room for one, and what it says already does not have to be said again.
#[test]
fn only_what_has_no_alert_is_news() {
    let news =
        |facts: Vec<Fact>| facts.iter().filter(|it| it.is_news()).map(|it| it.name).collect::<Vec<_>>();
    let alert = |code: &str, source: Option<&str>| json!({"code": code, "source": source, "text": "x"});
    let lost = |alerts: Value| {
        let mut state = with_signal(0, "lost", json!({"alerts": alerts}));
        state.sources[1].signal = st_api::Signal::Lost;
        news(arrives(&state, Some(&inputs(json!({"sound": {"signal": "late"}}))), None))
    };
    assert_eq!(lost(json!([])), ["Obraz zo strihu", "Zvuk", "Stránka PRE"]);
    assert_eq!(lost(json!([alert("no_picture", Some("pro"))])), ["Zvuk", "Stránka PRE"]);
    assert_eq!(lost(json!([alert("no_picture", Some("pre"))])), ["Obraz zo strihu", "Zvuk"]);
    assert_eq!(lost(json!([alert("no_sound", Some("pro"))])), ["Obraz zo strihu", "Stránka PRE"]);
    // Its picture comes, and is black. No alert says that.
    let black = inputs(json!({"picture": {"hasSignal": false}}));
    let late = with_signal(1, "late", json!({"alerts": [alert("no_picture", Some("pro"))]}));
    assert_eq!(news(arrives(&late, Some(&black), None)), ["Obraz zo strihu"]);

    let out = |alerts: Value| {
        let state = state(json!({
            "broadcast": {"on": true, "state": "retrying"}, "recording": {"on": true, "state": "failed", "fitsHours": 0},
            "alerts": alerts,
        }));
        let away = sent(json!({"recording": {"freeBytes": null}}));
        let mut all = news(departs(&state, &away, NOW, &at));
        all.extend(news(computer(Some(&state), away.now(), false, None)));
        all
    };
    let all = ["Vysielanie", "Záznam", "Disk na záznam"];
    assert_eq!(out(json!([])), all);
    for (n, code) in ["broadcast_down", "recording_failed", "disk_low"].into_iter().enumerate() {
        let mut others = all.to_vec();
        others.remove(n);
        assert_eq!(out(json!([alert(code, None)])), others, "{code}");
    }
}

/// Once it is over before anybody reads it, and for again and again there is an alert. Stav has it for a minute.
#[test]
fn pictures_that_are_missing_are_no_news() {
    let mut sent = Sent::default();
    let mut hears = |second: u64| {
        sent.hears(Some(outputs(json!({"pictures": {"leftOut": 1, "leftOutAtMs": NOW}}))), 1000 * second);
        let line = departs(&state(json!({})), &sent, NOW + 1000 * second, &at).remove(3);
        (line.mood, line.is_news())
    };
    assert_eq!([hears(0), hears(59), hears(60)], [(Bad, false), (Bad, false), (Good, false)]);
}

#[test]
fn an_outage_lasts_since_the_page_saw_it() {
    let at = |signal, at_ms| with_signal(1, signal, json!({"atMs": at_ms}));
    let mut outage = Outage::default();
    assert_eq!(outage.lasts_ms(NOW), None);
    outage.sees(Some(&at("ok", NOW)));
    assert_eq!(outage.lasts_ms(NOW), None);
    outage.sees(Some(&at("lost", NOW + 1000)));
    // Something else changes, and it goes on.
    outage.sees(Some(&at("off", NOW + 3000)));
    assert_eq!(outage.lasts_ms(NOW + 5000), Some(4000));
    assert_eq!(outage.lasts_ms(NOW), Some(0), "the clock was set");
    outage.sees(Some(&at("late", NOW + 6000)));
    assert_eq!(outage.lasts_ms(NOW + 7000), None, "it comes, but late");
    outage.sees(Some(&at("lost", NOW + 8000)));
    assert_eq!(outage.lasts_ms(NOW + 9000), Some(1000));
    let mut later = Outage::default();
    later.sees(Some(&at("lost", NOW)));
    later.sees(Some(&at("lost", NOW + 1000)));
    assert_eq!(later.lasts_ms(NOW + 2000), None, "it began before the page came");
    // Without a connection nobody sees what happens, and what comes after it does not say when it began.
    outage.sees(None);
    assert_eq!(outage.lasts_ms(NOW + 9000), None);
    outage.sees(Some(&at("lost", NOW + 8500)));
    assert_eq!(outage.lasts_ms(NOW + 9000), None);
    outage.sees(Some(&at("ok", NOW + 9000)));
    outage.sees(Some(&at("lost", NOW + 9500)));
    assert_eq!(outage.lasts_ms(NOW + 9600), Some(100));
}

fn outputs(other: Value) -> Outputs {
    let mut outputs = json!({
        "sinceMs": NOW,
        "pictures": {"made": 900, "late": 0, "leftOut": 0, "takesMs": 21},
        "broadcast": {"width": 3840, "height": 2160, "bytes": 0, "leftOut": 0},
        "recording": {"freeBytes": 742_000_000_000_u64, "leftOut": 0},
        "ndi": {"name": "STREAM-SNV (stream)", "signal": "ok", "receivers": 2},
        "back": {
            "sinceMs": NOW, "from": "engine", "pictures": 900, "missing": 0, "late": 0, "damaged": 0, "silentMs": 0, "unseen": 0,
            "faultAtMs": null,
        },
    });
    for (of, fields) in other.as_object().unwrap() {
        match (&mut outputs[of], fields) {
            (Value::Object(before), Value::Object(new)) => before.extend(new.clone()),
            (before, new) => *before = new.clone(),
        }
    }
    serde_json::from_value(outputs).unwrap()
}

pub(crate) fn sent(other: Value) -> Sent {
    let mut sent = Sent::default();
    sent.hears(Some(outputs(other)), 0);
    sent
}

const NDI: Line = (Good, "NDI", "STREAM-SNV (stream)", "ide", "berie si ho 2×");
const PICTURES: Line = (Good, "Obrazy načas", "každú sekundu ich má byť 30", "všetky", "");
const WAY: Line = (Off, "Spojenie s restreamerom", "či všetko odíde hneď", "nevysiela sa", "bez výpadku");
const OUTPUT: Line = (Good, "Výstup", "priamo z kódovania, nevysiela sa", "bez chyby", "");

#[test]
fn what_goes_out_is_said_with_its_rate_and_its_size() {
    // It has ended, and since when it was on is said until the next one.
    let ended = json!({"on": false, "state": "off", "sinceMs": NOW - 60_000});
    let ended = state(json!({"broadcast": ended, "recording": ended}));
    let nothing = departs(&ended, &sent(json!({})), NOW, &at);
    let quiet = [
        (Off, "Vysielanie", "do restreamera, 3840 × 2160", "nevysiela sa", ""),
        (Off, "Záznam", "", "nenahráva sa", ""),
        NDI,
        PICTURES,
        WAY,
        OUTPUT,
    ];
    assert_eq!(lines(&nothing), quiet);

    let service = state(json!({
        "broadcast": {"on": true, "state": "live", "sinceMs": NOW - 60_000},
        "recording": {"on": true, "state": "writing", "file": "a.mkv", "sinceMs": NOW - 9000},
    }));
    let mut sent = sent(json!({"recording": {"bytes": 8_340_000_000_u64}}));
    let all = departs(&service, &sent, NOW, &at);
    assert_eq!(lines(&all)[0], (Good, "Vysielanie", "do restreamera, 3840 × 2160", "ide", "od @60"));
    assert_eq!(lines(&all)[1], (Good, "Záznam", "a.mkv", "8,3 GB", "od @9"));
    sent.hears(Some(outputs(json!({"broadcast": {"bytes": 2_375_000}, "recording": {"bytes": null}}))), 1000);
    let all = departs(&service, &sent, NOW, &at);
    assert_eq!((lines(&all)[0].3, lines(&all)[1].3), ("19,0 Mbit/s", "zapisuje sa"));

    let away = departs(&service, &Sent::default(), NOW, &at);
    let unknown = [
        (Good, "Vysielanie", "do restreamera", "ide", "od @60"),
        (Good, "Záznam", "a.mkv", "zapisuje sa", "od @9"),
        (Off, "NDI", "", "nedá sa zistiť", ""),
        (Off, "Obrazy načas", "každú sekundu ich má byť 30", "nedá sa zistiť", ""),
    ];
    assert_eq!(lines(&away), unknown);
}

#[test]
fn the_rate_is_that_of_the_last_seconds() {
    let live = state(json!({"broadcast": {"on": true, "state": "live"}}));
    let rate = |sent: &Sent| lines(&departs(&live, sent, NOW, &at))[0].3.to_owned();
    let bytes = |bytes: u64| Some(outputs(json!({"broadcast": {"bytes": bytes}})));
    let mut sent = Sent::default();
    for second in 0..=10_u64 {
        // 8 Mbit/s, and 16 from the fourth second on.
        sent.hears(bytes(1_000_000 * (second + second.saturating_sub(4))), 1000 * second);
    }
    assert_eq!(rate(&sent), "16,0 Mbit/s");
    sent.hears(bytes(19_000_000), 13_000);
    assert_eq!(rate(&sent), "12,0 Mbit/s", "from the seventh second on, with 10 MB");
    // The engine began anew, and then it does not answer.
    let new = |bytes: u64| Some(outputs(json!({"sinceMs": NOW + 1, "broadcast": {"bytes": bytes}})));
    sent.hears(new(5), 14_000);
    assert_eq!(rate(&sent), "ide");
    sent.hears(new(1_000_005), 15_000);
    assert_eq!(rate(&sent), "8,0 Mbit/s");
    sent.hears(None, 16_000);
    assert_eq!((rate(&sent), sent.now()), ("ide".into(), None));
}

/// Before a broadcast and in an outage nothing goes out, and that time does not belong to it.
#[test]
fn the_rate_is_that_of_the_time_in_which_something_goes_out() {
    let live = state(json!({"broadcast": {"on": true, "state": "live"}}));
    let rate = |sent: &Sent| lines(&departs(&live, sent, NOW, &at))[0].3.to_owned();
    let bytes = |bytes: u64| Some(outputs(json!({"broadcast": {"bytes": bytes}})));
    let mut sent = Sent::default();
    for (second, all) in [(0, 7), (1, 7), (2, 7), (3, 1_000_007), (4, 2_000_007)] {
        sent.hears(bytes(all), 1000 * second);
    }
    assert_eq!(rate(&sent), "8,0 Mbit/s");
    sent.hears(bytes(2_000_007), 5000);
    assert_eq!(rate(&sent), "ide", "nothing went out");
    // The phone slept for minutes, and its clock did not.
    sent.pauses();
    sent.hears(bytes(400_000_000), 5500);
    assert_eq!(rate(&sent), "ide");
    sent.hears(bytes(401_000_000), 6500);
    assert_eq!(rate(&sent), "8,0 Mbit/s");
}

#[test]
fn what_does_not_go_out_is_seen_at_once() {
    let well = sent(json!({}));
    let broadcast = |state: &str| {
        let wanted = json!({"broadcast": {"on": true, "state": state, "sinceMs": NOW}});
        let all = departs(&self::state(wanted), &well, NOW, &at);
        (lines(&all)[0].0, lines(&all)[0].3.to_owned(), lines(&all)[0].4.to_owned())
    };
    let since = "zapnuté od @0".to_owned();
    assert_eq!(broadcast("connecting"), (Bad, "spája sa".into(), since.clone()));
    assert_eq!(broadcast("retrying"), (Bad, "výpadok, spája sa znova".into(), since));
    let recording = |state: &str| {
        let wanted = json!({"recording": {"on": true, "state": state, "sinceMs": NOW}});
        let all = departs(&self::state(wanted), &well, NOW, &at);
        (lines(&all)[1].0, lines(&all)[1].3.to_owned(), lines(&all)[1].4.to_owned())
    };
    assert_eq!(recording("failed"), (Bad, "nedá sa zapísať".into(), "zapnutý od @0".into()));
    assert_eq!(recording("starting"), (Good, "začína sa".into(), "od @0".into()));

    let nothing = state(json!({}));
    let slow = sent(json!({"broadcast": {"leftOut": 2}, "recording": {"leftOut": 1}}));
    let all = departs(&nothing, &slow, NOW, &at);
    assert_eq!(lines(&all)[0].2, "restreameru chýbali 2 obrazy");
    assert_eq!(lines(&all)[1].2, "v záznamoch chýbal 1 obraz");

    let ndi = |ndi: Value| departs(&nothing, &sent(json!({"ndi": ndi})), NOW, &at)[2].clone();
    let lost = ndi(json!({"signal": "lost", "error": "no nstack"}));
    assert_eq!(lines(&[lost]), [(Bad, "NDI", "STREAM-SNV (stream)", "nejde", "")]);
    assert_eq!(lines(&[ndi(Value::Null)]), [(Bad, "NDI", "", "neodpovedá", "")]);
    assert_eq!(ndi(json!({"receivers": 0})).more, "nikto si ho neberie");

    let pictures = |at_ms: Option<u64>| {
        let left_out = json!({"pictures": {"leftOut": 12, "leftOutAtMs": at_ms}});
        let all = departs(&nothing, &sent(left_out), NOW, &at);
        let (mood, _, about, says, more) = lines(&all)[3];
        assert_eq!((about, says), (PICTURES.2, "chýbalo 12 obrazov"));
        (mood, more.to_owned())
    };
    assert_eq!(pictures(Some(NOW - 59_999)), (Bad, "naposledy o @59".into()));
    assert_eq!(pictures(Some(NOW - 60_000)), (Good, "naposledy o @60".into()), "it is over");
    assert_eq!(pictures(None), (Good, String::new()));
}

/// It is what a viewer gets, so what is wrong there is said, whatever the other lines think of it.
#[test]
fn the_faults_of_the_output_are_said() {
    let output = |alerts: Value, back: Value| {
        let state = state(json!({"broadcast": {"on": true, "state": "live"}, "alerts": alerts}));
        departs(&state, &sent(json!({"back": back})), NOW, &at).remove(5)
    };
    let of = |back: Value| output(json!([]), back);
    let about = "ako ho dostáva divák, späť z restreamera";
    let well = of(json!({"from": "restreamer"}));
    assert_eq!(lines(&[well]), [(Good, "Výstup", about, "bez chyby", "")]);

    let faults = json!({
        "from": "restreamer", "missing": 3, "late": 1, "damaged": 2, "silentMs": 40, "faultAtMs": NOW - 59_999,
    });
    let bad = of(faults.clone());
    let more = "chýbali 3, meškal 1, poškodené boli 2, chýbalo 40 ms zvuku, naposledy o @59";
    assert_eq!(lines(std::slice::from_ref(&bad)), [(Bad, "Výstup", about, "6 zlých obrazov", more)]);
    assert!(!bad.is_news(), "it is over");
    let over = |fields: Value| {
        let mut back = faults.clone();
        back.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        let fact = of(back);
        (fact.mood, fact.says, fact.more)
    };
    let first = json!({"missing": 1, "late": 0, "damaged": 0, "silentMs": 0, "faultAtMs": NOW - 60_000});
    assert_eq!(over(first), (Good, "1 zlý obraz".into(), "chýbal 1, naposledy o @60".into()));
    let silent = json!({"missing": 0, "late": 0, "damaged": 0});
    assert_eq!(over(silent), (Bad, "výpadok zvuku".into(), "chýbalo 40 ms zvuku, naposledy o @59".into()));

    // What the computer had no time for is no fault.
    let unseen = |at: u64| of(json!({"from": "restreamer", "unseen": 12, "unseenAtMs": at}));
    let stood = "PGM vynechalo 12, lebo počítač nestíhal";
    assert_eq!(lines(&[unseen(NOW - 60_000)]), [(Good, "Výstup", about, "bez chyby", stood)]);
    // While that goes on, nobody can say that there is none.
    assert_eq!(lines(&[unseen(NOW - 59_999)]), [(Off, "Výstup", about, "chybu nevidno", stood)]);
    let both = json!({"missing": 0, "late": 0, "damaged": 0, "unseen": 1, "unseenAtMs": NOW});
    let stood = "chýbalo 40 ms zvuku, naposledy o @59, PGM vynechalo 1, lebo počítač nestíhal";
    assert_eq!(over(both), (Bad, "výpadok zvuku".into(), stood.into()));

    // It does not come back, or what looks at it does not run. An outage has an alert.
    let gone = of(json!({"from": null, "missing": 3}));
    assert_eq!(lines(std::slice::from_ref(&gone)), [(Bad, "Výstup", about, "nevracia sa", "")]);
    assert!(gone.is_news());
    let down = json!([{"code": "broadcast_down", "source": null, "text": "x"}]);
    assert!(!output(down, json!({"from": null})).is_news());
    let none = of(Value::Null);
    assert_eq!(lines(std::slice::from_ref(&none)), [(Bad, "Výstup", "", "kontrola neodpovedá", "")]);
    assert!(none.is_news());
}

#[test]
fn the_way_to_restreamer_can_be_too_slow() {
    let live = state(json!({"broadcast": {"on": true, "state": "live"}}));
    let way = |state: &State, sends: Value| {
        let all = departs(state, &sent(json!({"broadcast": sends})), NOW, &at);
        let (mood, _, _, says, more) = lines(&all)[4];
        (mood, says.to_owned(), more.to_owned())
    };
    assert_eq!(way(&live, json!({})), (Good, "stíha".into(), "bez výpadku".into()));
    assert_eq!(way(&live, json!({"waitsMs": 499, "outages": 2})), (Good, "stíha".into(), "2 výpadky".into()));
    assert_eq!(
        way(&live, json!({"waitsMs": 500, "outages": 1})),
        (Bad, "mešká 0,5 s".into(), "1 výpadok".into())
    );
    for without in ["connecting", "retrying"] {
        let on = state(json!({"broadcast": {"on": true, "state": without}}));
        assert_eq!(way(&on, json!({"outages": 1})), (Bad, "nie je".into(), "1 výpadok".into()));
    }
    // What still waits when somebody has ended it is of no use.
    assert_eq!(way(&state(json!({})), json!({"waitsMs": 1900})).0, Off);
}

#[test]
fn the_quality_of_the_way_from_the_strih_is_said() {
    let way = |picture: Value| {
        let all = arrives(&state(json!({})), Some(&inputs(json!({"picture": picture}))), None);
        assert_eq!(lines(&all)[1..4], [SOUND, PRE, POST]);
        all[4..].to_vec()
    };
    assert_eq!(way(json!({})), []);
    let quality =
        |now, lowest| way(json!({"quality": {"bitsPerPixel": now, "lowestInHour": lowest}})).remove(0);
    let name = ("Kvalita obrazu zo strihu", "JPEG XS, najlepšia je 8");
    assert_eq!(lines(&[quality(8, 8)]), [(Good, name.0, name.1, "8 bitov na bod", "")]);
    assert_eq!(lines(&[quality(8, 5)]), [(Good, name.0, name.1, "8 bitov na bod", "za hodinu najmenej 5")]);
    let lower = quality(4, 4);
    assert_eq!(lines(std::slice::from_ref(&lower)), [(Bad, name.0, name.1, "4 bity na bod", "")]);
    assert!(!lower.is_news(), "the picture is whole all the same");

    let resent = |asked, slices, late| {
        let resends = json!({"resendHoldMs": 800, "asked": asked, "askedSlices": slices, "recovered": 0, "tooLate": late});
        let all = way(resends);
        let (mood, name, about, says, more) = lines(&all)[0];
        assert_eq!((mood, name, about), (Good, "Poslané znova", "čo sa po ceste stratilo"));
        (says.to_owned(), more.to_owned())
    };
    assert_eq!(resent(0, 0, 0), ("nič".into(), "".into()));
    assert_eq!(resent(2, 1, 0), ("3 časti".into(), "všetko prišlo včas".into()));
    assert_eq!(resent(103, 0, 7), ("103 častí".into(), "neskoro prišlo 7".into()));
}

/// Nobody says it.
const MEMORY: Line = (Off, "Pamäť", "", "nedá sa zistiť", "");
const CLOCK: Line = (Off, "Hodiny", "spoločný čas so strihom", "nedá sa zistiť", "");

pub(crate) fn encoded(seconds: Value) -> Outputs {
    outputs(json!({
        "seconds": seconds,
        "encoding": {
            "picture": {
                "codec": "H.264 High", "by": "RTX 3050", "width": 3840, "height": 2160, "perSecond": 30,
                "kbit": 19_000, "keyMs": 2000,
            },
            "sound": {"codec": "AAC-LC", "kbit": 320, "hz": 48_000, "channels": 2},
        },
    }))
}

#[test]
fn it_is_said_how_it_is_encoded() {
    let second = |kbit: u32| json!({"longestMs": 7, "leftOut": 0, "kbit": kbit});
    // Of these only the last six count.
    let seconds: Vec<_> = [900_000, 5000, 6000, 5000, 6000, 5000, 6000].map(second).into();
    let right = [
        (Good, "Obraz", "H.264 High, kóduje RTX 3050", "3840 × 2160", "30 obrazov za sekundu"),
        (Good, "Dátový tok obrazu", "pokojný obraz potrebuje menej", "5,5 Mbit/s", "najviac 19,0 Mbit/s"),
        (Good, "Kľúčový obraz", "od neho sa pripojí nový divák", "každé 2 s", ""),
        (Good, "Zvuk", "AAC-LC", "320 kbit/s", "48 kHz, stereo"),
    ];
    assert_eq!(lines(&encoding(Some(&encoded(json!(seconds))))), right);
    assert_eq!(encoding(Some(&encoded(json!([]))))[1].says, "nedá sa zistiť");
    let mut sound = encoded(json!([]));
    let mut channels = |many| {
        sound.encoding.as_mut().unwrap().sound.channels = many;
        encoding(Some(&sound))[3].more.clone()
    };
    assert_eq!([channels(1), channels(6)], ["48 kHz, mono", "48 kHz, 6 kanálov"]);
    // An older engine does not say it.
    for nothing in [None, Some(&outputs(json!({})))] {
        assert_eq!(lines(&encoding(nothing)), [(Off, "Obraz", "", "nedá sa zistiť", "")]);
    }
}

#[test]
fn the_clock_and_the_memory_are_said() {
    let of = |more: Value| {
        let mut this = json!({"processor": {}, "card": {}, "programs": []});
        this.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let all = computer(None, None, false, Some(&serde_json::from_value(this).unwrap()));
        let all =
            lines(&all)[2..].iter().map(|it| (it.0, it.1.to_owned(), it.3.to_owned())).collect::<Vec<_>>();
        <[_; 2]>::try_from(all).unwrap()
    };
    let right = |memory: (Mood, &str), clock: (Mood, &str)| {
        [("Pamäť", memory), ("Hodiny", clock)].map(|(name, it)| (it.0, name.to_owned(), it.1.to_owned()))
    };
    assert_eq!(of(json!({})), right((Off, "nedá sa zistiť"), (Off, "nedá sa zistiť")));
    assert_eq!(
        of(json!({"memoryPercent": 94, "clockLocked": true})),
        right((Good, "94 %"), (Good, "v takte"))
    );
    assert_eq!(
        of(json!({"memoryPercent": 95, "clockLocked": false})),
        right((Bad, "95 %"), (Bad, "mimo taktu"))
    );
}

#[test]
fn the_computer_says_when_it_is_too_much() {
    let this = |processor: Value, card: Value| -> Computer {
        serde_json::from_value(json!({"processor": processor, "card": card, "programs": []})).unwrap()
    };
    let state = |other: Value| {
        let mut recording = json!({"on": false, "state": "off"});
        recording.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
        self::state(json!({"recording": recording}))
    };
    let well = this(json!({"percent": 18, "celsius": 64}), json!({"percent": 89, "celsius": 89}));
    let all = computer(Some(&state(json!({"fitsHours": 26}))), Some(&outputs(json!({}))), false, Some(&well));
    let right = [
        (Good, "Obraz je hotový za", "najviac môže 33 ms", "21 ms", ""),
        (Good, "Procesor", "", "18 %", "64 °C"),
        (Good, "Grafická karta", "", "89 %", "89 °C"),
        (Good, "Disk na záznam", "742 GB voľných", "ešte 26 hodín", ""),
        MEMORY,
        CLOCK,
    ];
    assert_eq!(lines(&all), right);

    let much = this(json!({"percent": 90, "celsius": 40}), json!({"percent": 40, "celsius": 90}));
    let slow = outputs(json!({"pictures": {"takesMs": 34}, "recording": {"freeBytes": 60_000_000_000_u64}}));
    let mut low = state(json!({"fitsHours": 3}));
    low.alerts = serde_json::from_value(json!([{"code": "disk_low", "text": "x"}])).unwrap();
    let all = computer(Some(&low), Some(&slow), false, Some(&much));
    assert_eq!(all.iter().map(|it| it.mood).collect::<Vec<_>>(), [Bad, Bad, Bad, Bad, Off, Off]);
    assert_eq!(lines(&all)[3], (Bad, "Disk na záznam", "60,0 GB voľných", "ešte 3 hodiny", ""));
    for (just, mood) in [(33, Good), (34, Bad)] {
        let takes = outputs(json!({"pictures": {"takesMs": just}}));
        assert_eq!(computer(Some(&low), Some(&takes), false, None)[0].mood, mood, "{just} ms");
    }

    // The engine does not answer.
    let hot = this(json!({"celsius": 91}), json!({}));
    let unknown = |name, about| (Off, name, about, "nedá sa zistiť", "");
    let takes = unknown("Obraz je hotový za", "najviac môže 33 ms");
    let hours = |hours: Value| state(json!({"fitsHours": hours}));
    let all = computer(Some(&hours(Value::Null)), None, false, Some(&hot));
    let (processor, card) = ((Bad, "Procesor", "", "91 °C", ""), unknown("Grafická karta", ""));
    assert_eq!(lines(&all), [takes, processor, card, unknown("Disk na záznam", ""), MEMORY, CLOCK]);
    // Before the page has heard of it at all.
    assert_eq!(lines(&computer(None, None, true, None)), [unknown("Procesor", ""), card]);
    // The computer says itself how busy it is.
    let all = computer(Some(&low), Some(&slow), true, Some(&much));
    let sure: Vec<_> = all.iter().map(|it| (it.mood, it.is_old)).collect();
    assert_eq!(sure, [(Off, true), (Bad, false), (Bad, false), (Off, true), (Off, false), (Off, false)]);

    let away = outputs(json!({"recording": {"freeBytes": null}}));
    let full = outputs(json!({"recording": {"freeBytes": 5_000_000_000_u64}}));
    let disk = |outputs| lines(&computer(Some(&hours(json!(0))), outputs, false, None))[3].3.to_owned();
    assert_eq!(disk(Some(&away)), "chýba");
    assert_eq!([disk(Some(&full)), disk(None)], ["menej než hodina"; 2]);
    assert_eq!(computer(Some(&hours(json!(0))), Some(&away), false, None)[3].mood, Bad);
    // What has to stay free is not room for a recording.
    let kept = |free: u64, keeps: u32| {
        let there = outputs(json!({"recording": {"freeBytes": free}}));
        let settings = Some(Settings { keep_free_gb: keeps, ..Settings::default() });
        let state = State { settings, ..hours(json!(0)) };
        lines(&computer(Some(&state), Some(&there), false, None))[3].3.to_owned()
    };
    assert_eq!(kept(5_000_000_000, 5), "plný");
    assert_eq!([kept(5_000_000_001, 5), kept(5_000_000_000, 4)], ["menej než hodina"; 2]);
}

#[test]
fn the_programs_run_or_not() {
    let one = |id: &str, state: &str, since: Option<u64>, restarts: u32| json!({"id": id, "state": state, "sinceMs": since.map(|s| NOW - 1000 * s), "restarts": restarts});
    let all = |programs: Vec<Value>| -> Vec<Fact> {
        let computer = json!({"processor": {}, "card": {}, "programs": programs});
        programs_of(serde_json::from_value(computer).unwrap())
    };
    fn programs_of(computer: Computer) -> Vec<Fact> {
        programs(Some(&computer), &at)
    }
    let well = all(vec![
        one("engine", "runs", Some(90), 0),
        one("out", "runs", Some(80), 1),
        one("ndi", "runs", Some(70), 2),
        one("pages", "runs", Some(60), 0),
        one("view", "runs", Some(50), 0),
        one("final", "runs", Some(40), 0),
    ]);
    let right = [
        (Good, "Obraz a vysielanie", "", "beží", "od @90"),
        (Good, "Záznam a NDI", "", "beží", "od @70, 3 pády"),
        (Good, "Stránky PRE a POST", "", "beží", "od @60"),
        (Good, "Živý obraz na tejto stránke", "", "beží", "od @50"),
        (Good, "Kontrola výstupu", "", "beží", "od @40"),
    ];
    assert_eq!(lines(&well), right);

    let ill = all(vec![
        one("engine", "starts", None, 0),
        one("out", "runs", Some(80), 0),
        one("ndi", "fails", None, 4),
        one("pages", "off", None, 0),
        one("view", "something-new", None, 0),
    ]);
    let right = [
        (Bad, "Obraz a vysielanie", "", "spúšťa sa", ""),
        (Bad, "Záznam a NDI", "len NDI", "padá, spúšťa sa znova", "4 pády"),
        (Bad, "Stránky PRE a POST", "", "nebeží", ""),
        (Off, "Živý obraz na tejto stránke", "", "nedá sa zistiť", ""),
    ];
    assert_eq!(lines(&ill), right);
    // From the best to the worst: the line is about the one that is worse.
    let states = ["runs", "something-new", "starts", "fails", "off"];
    for pair in states.windows(2) {
        let says = |out: &str, ndi: &str| {
            let both = all(vec![one("out", out, None, 0), one("ndi", ndi, None, 0)]);
            (both[0].about.clone(), both[0].says.clone())
        };
        let (out, ndi) = (says(pair[1], pair[0]), says(pair[0], pair[1]));
        assert_eq!((&out.0[..], &ndi.0[..]), ("len záznam", "len NDI"), "{pair:?}");
        assert_eq!(out.1, ndi.1);
    }

    let unknown = [(Off, "Ako bežia", "", "nedá sa zistiť", "")];
    assert_eq!(lines(&all(vec![])), unknown);
    assert_eq!(lines(&programs(None, &at)), unknown);
}
