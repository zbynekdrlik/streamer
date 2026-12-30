use serde_json::{Value, json};
use st_api::{Computer, Inputs, Outputs, State};
use st_ui::control::Mood::{self, Bad, Good, Off};
use st_ui::state::{Fact, Outage, Sent, arrives, computer, departs, programs};

use crate::control::{NOW, state, with_signal};

/// Mood, name, about, says and more.
type Line<'a> = (Mood, &'a str, &'a str, &'a str, &'a str);

fn lines(facts: &[Fact]) -> Vec<Line<'_>> {
    facts.iter().map(|it| (it.mood, it.name, &it.about[..], &it.says[..], &it.more[..])).collect()
}

/// A time as its distance from the beginning of the test, in seconds.
fn at(ms: u64) -> String {
    format!("@{}", ms.abs_diff(NOW) / 1000)
}

fn inputs(other: Value) -> Inputs {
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
    let from = "strih-snv, oneskorenie 0,9 s";
    let elsewhere = with_signal(1, "off", json!({"program": "pre"}));
    assert_eq!(picture(&elsewhere, Some(65_000)), line(from, "neprichádza", "už 1 min"));
    let late = with_signal(1, "late", json!({}));
    assert_eq!(picture(&late, None), line(from, "mešká", "chýbali 3 obrazy"));

    let all = arrives(&with_signal(2, "lost", json!({})), Some(&there), None);
    assert_eq!(lines(&all)[3], (Bad, "Stránka POST", "", "neprichádza", ""));
    for (signal, says) in [("late", "vypadáva"), ("lost", "neprichádza"), ("off", "neprichádza")] {
        let sound = inputs(json!({"sound": {"signal": signal, "lost": 72_000}}));
        let all = arrives(&state(json!({})), Some(&sound), None);
        assert_eq!(lines(&all)[1], (Bad, "Zvuk", SOUND.2, says, "chýbalo 1,5 s zvuku"));
    }
}

#[test]
fn an_outage_lasts_since_the_page_saw_it() {
    let at = |signal, at_ms| with_signal(1, signal, json!({"atMs": at_ms}));
    let mut outage = Outage::default();
    assert_eq!(outage.lasts_ms(NOW), None);
    outage.sees(&at("ok", NOW));
    assert_eq!(outage.lasts_ms(NOW), None);
    outage.sees(&at("lost", NOW + 1000));
    // Something else changes, and it goes on.
    outage.sees(&at("off", NOW + 3000));
    assert_eq!(outage.lasts_ms(NOW + 5000), Some(4000));
    assert_eq!(outage.lasts_ms(NOW), Some(0), "the clock was set");
    outage.sees(&at("late", NOW + 6000));
    assert_eq!(outage.lasts_ms(NOW + 7000), None, "it comes, but late");
    outage.sees(&at("lost", NOW + 8000));
    assert_eq!(outage.lasts_ms(NOW + 9000), Some(1000));
    let mut later = Outage::default();
    later.sees(&at("lost", NOW));
    later.sees(&at("lost", NOW + 1000));
    assert_eq!(later.lasts_ms(NOW + 2000), None, "it began before the page came");
}

fn outputs(other: Value) -> Outputs {
    let mut outputs = json!({
        "sinceMs": NOW,
        "pictures": {"made": 900, "late": 0, "leftOut": 0, "takesMs": 21},
        "broadcast": {"width": 3840, "height": 2160, "bytes": 0, "leftOut": 0},
        "recording": {"freeBytes": 742_000_000_000_u64, "leftOut": 0},
        "ndi": {"name": "STREAM-SNV (stream)", "signal": "ok", "receivers": 2},
    });
    for (of, fields) in other.as_object().unwrap() {
        match (&mut outputs[of], fields) {
            (Value::Object(before), Value::Object(new)) => before.extend(new.clone()),
            (before, new) => *before = new.clone(),
        }
    }
    serde_json::from_value(outputs).unwrap()
}

fn sent(other: Value) -> Sent {
    let mut sent = Sent::default();
    sent.hears(Some(outputs(other)), 0);
    sent
}

const NDI: Line = (Good, "NDI", "STREAM-SNV (stream)", "ide", "berie si ho 2×");
const PICTURES: Line = (Good, "Obrazy načas", "každú sekundu ich má byť 30", "všetky", "");

#[test]
fn what_goes_out_is_said_with_its_rate_and_its_size() {
    let nothing = departs(&state(json!({})), &sent(json!({})), NOW, &at);
    let quiet = [
        (Off, "Vysielanie", "do restreamera, 3840 × 2160", "nevysiela sa", ""),
        (Off, "Záznam", "", "nenahráva sa", ""),
        NDI,
        PICTURES,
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
    sent.hears(bytes(16_000_000), 13_000);
    assert_eq!(rate(&sent), "8,0 Mbit/s", "from the seventh second on, with 10 MB");
    // The engine began anew, and then it does not answer.
    let new = |bytes: u64| Some(outputs(json!({"sinceMs": NOW + 1, "broadcast": {"bytes": bytes}})));
    sent.hears(new(5), 14_000);
    assert_eq!(rate(&sent), "ide");
    sent.hears(new(1_000_005), 15_000);
    assert_eq!(rate(&sent), "8,0 Mbit/s");
    sent.hears(None, 16_000);
    assert_eq!((rate(&sent), sent.now()), ("ide".into(), None));
}

#[test]
fn what_does_not_go_out_is_seen_at_once() {
    let well = sent(json!({}));
    let broadcast = |state: &str| {
        let wanted = json!({"broadcast": {"on": true, "state": state, "sinceMs": NOW}});
        let all = departs(&self::state(wanted), &well, NOW, &at);
        (lines(&all)[0].0, lines(&all)[0].3.to_owned())
    };
    assert_eq!(broadcast("connecting"), (Bad, "spája sa".into()));
    assert_eq!(broadcast("retrying"), (Bad, "výpadok, spája sa znova".into()));
    let recording = |state: &str| {
        let wanted = json!({"recording": {"on": true, "state": state}});
        let all = departs(&self::state(wanted), &well, NOW, &at);
        (lines(&all)[1].0, lines(&all)[1].3.to_owned())
    };
    assert_eq!(recording("failed"), (Bad, "nedá sa zapísať".into()));
    assert_eq!(recording("starting"), (Good, "začína sa".into()));

    let nothing = state(json!({}));
    let slow = sent(json!({"broadcast": {"leftOut": 2}, "recording": {"leftOut": 1}}));
    let all = departs(&nothing, &slow, NOW, &at);
    assert_eq!(lines(&all)[0].2, "do restreamera chýbali 2 obrazy");
    assert_eq!(lines(&all)[1].2, "v záznamoch chýbal 1 obraz");

    let ndi = |ndi: Value| departs(&nothing, &sent(json!({"ndi": ndi})), NOW, &at)[2].clone();
    let lost = ndi(json!({"signal": "lost", "error": "no nstack"}));
    assert_eq!(lines(std::slice::from_ref(&lost)), [(Bad, "NDI", "STREAM-SNV (stream)", "nejde", "")]);
    assert_eq!(lost.why.as_deref(), Some("no nstack"));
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
    let all = computer(&state(json!({"fitsHours": 26})), Some(&outputs(json!({}))), Some(&well));
    let right = [
        (Good, "Obraz je hotový za", "najviac môže 33 ms", "21 ms", ""),
        (Good, "Procesor", "", "18 %", "64 °C"),
        (Good, "Grafická karta", "", "89 %", "89 °C"),
        (Good, "Disk na záznam", "742 GB voľných", "ešte 26 hodín", ""),
    ];
    assert_eq!(lines(&all), right);

    let much = this(json!({"percent": 90, "celsius": 40}), json!({"percent": 40, "celsius": 90}));
    let slow = outputs(json!({"pictures": {"takesMs": 34}, "recording": {"freeBytes": null}}));
    let mut low = state(json!({"fitsHours": 3}));
    low.alerts = serde_json::from_value(json!([{"code": "disk_low", "text": "x"}])).unwrap();
    let all = computer(&low, Some(&slow), Some(&much));
    assert_eq!(all.iter().map(|it| it.mood).collect::<Vec<_>>(), [Bad; 4]);
    assert_eq!(lines(&all)[3], (Bad, "Disk na záznam", "", "ešte 3 hodiny", ""));
    for (just, mood) in [(33, Good), (34, Bad)] {
        let takes = outputs(json!({"pictures": {"takesMs": just}}));
        assert_eq!(computer(&low, Some(&takes), None)[0].mood, mood, "{just} ms");
    }

    // What nobody knows is not there.
    assert_eq!(computer(&state(json!({})), None, None), []);
    let hot = this(json!({"celsius": 91}), json!({}));
    let all = computer(&state(json!({})), None, Some(&hot));
    assert_eq!(lines(&all), [(Bad, "Procesor", "", "91 °C", "")]);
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
    ]);
    let right = [
        (Good, "Obraz a vysielanie", "", "beží", "od @90"),
        (Good, "Záznam a NDI", "", "beží", "od @70, spadol 3×"),
        (Good, "Stránky PRE a POST", "", "beží", "od @60"),
        (Good, "Živý obraz na tejto stránke", "", "beží", "od @50"),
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
        (Bad, "Záznam a NDI", "len NDI", "padá, spúšťa sa znova", "spadol 4×"),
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
