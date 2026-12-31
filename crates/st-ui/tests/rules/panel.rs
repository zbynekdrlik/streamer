use serde_json::{Value, json};
use st_api::Computer;
use st_ui::control::Mood::{Bad, Good, Off};
use st_ui::panel::{Graph, Line, Tone, comes, computer, encoding, goes, time};
use st_ui::state::{arrives, computer as of_computer, departs, old};

use crate::control::{NOW, state, with_signal};
use crate::state::{at, encoded, inputs, sent};

fn seconds(all: &[(u32, u32, u32)]) -> Value {
    let second = |(longest, left_out, kbit): &(u32, u32, u32)| json!({"longestMs": longest, "leftOut": left_out, "kbit": kbit});
    all.iter().map(second).collect()
}

fn bar(tone: Tone, path: &str) -> (Tone, String) {
    (tone, path.into())
}

#[test]
fn the_time_of_a_picture_is_drawn_for_a_minute() {
    let outputs = encoded(seconds(&[(7, 0, 0), (25, 0, 0), (7, 1, 0), (48, 0, 0), (24, 0, 0)]));
    let right = Graph {
        tone: Tone::Calm,
        value: "24".into(),
        unit: "ms",
        limit: "z 33 ms".into(),
        // Four units for each second, and the line of the limit is 76 high.
        bars: vec![
            bar(Tone::Calm, "M220 100v-16h3v16zM236 100v-55h3v55z"),
            bar(Tone::Near, "M224 100v-58h3v58zM232 100v-100h3v100z"),
            bar(Tone::Bad, "M228 100v-16h3v16z"),
        ],
        foot: "Od @0 nechýba ani jeden obraz".into(),
        is_bad: true,
    };
    assert_eq!(time(Some(&outputs), &at), Some(right));
    assert_eq!(time(None, &at), None);
    assert_eq!(time(Some(&encoded(json!([]))), &at), None, "it has just begun");
}

#[test]
fn a_whole_minute_has_a_bar_for_each_second() {
    let graph = time(Some(&encoded(seconds(&[(7, 0, 0); 61]))), &at).unwrap();
    assert_eq!(graph.bars.len(), 1);
    assert_eq!(graph.bars[0].1.matches('M').count(), 60);
    assert!(graph.bars[0].1.starts_with("M0 ") && graph.bars[0].1.contains("M236 "));
    // What takes no time is seen too.
    assert_eq!(time(Some(&encoded(seconds(&[(0, 0, 0)]))), &at).unwrap().bars[0].1, "M236 100v-1h3v1z");
}

#[test]
fn a_picture_that_is_missing_is_told_with_its_time() {
    let foot = |left_out: u64, last: Option<u64>| {
        let mut outputs = encoded(seconds(&[(7, 0, 0)]));
        (outputs.pictures.left_out, outputs.pictures.left_out_at_ms) = (left_out, last);
        let graph = time(Some(&outputs), &at).unwrap();
        assert!(!graph.is_bad, "it was not in this minute");
        graph.foot
    };
    assert_eq!(foot(3, Some(NOW + 9000)), "Chýbali 3 obrazy, naposledy o @9");
    assert_eq!(foot(1, None), "Chýbal 1 obraz");
}

#[test]
fn the_encoding_is_drawn_against_what_it_may_be() {
    let outputs = encoded(seconds(&[(7, 0, 9500), (7, 0, 19_000)]));
    let right = Graph {
        tone: Tone::Calm,
        value: "14,3".into(),
        unit: "Mbit/s",
        limit: "najviac 19,0 Mbit/s".into(),
        bars: vec![bar(Tone::Calm, "M232 100v-38h3v38zM236 100v-76h3v76z")],
        foot: "3840 × 2160, 30 obr./s, H.264 High".into(),
        is_bad: false,
    };
    assert_eq!(encoding(Some(&outputs)), Some(right));
    assert_eq!([encoding(None), encoding(Some(&encoded(json!([]))))], [None, None]);
}

fn line(mood: st_ui::control::Mood, name: &'static str, says: &str) -> Line {
    Line { mood, name, says: says.into(), is_old: false }
}

#[test]
fn the_lines_are_those_of_stav_with_shorter_names() {
    let quality = json!({"bitsPerPixel": 8, "lowestInHour": 8});
    let there = inputs(json!({"picture": {"quality": quality, "lost": 2, "dropped": 5, "surplus": 4}}));
    let of = |state: &_, inputs| comes(&arrives(state, inputs, None), inputs);
    let [picture, sound] = [line(Good, "Obraz", "ide"), line(Good, "Zvuk", "ide")];
    let lost = line(Good, "Stratené obrazy", "3");
    let all = [picture.clone(), lost, line(Good, "Kvalita", "8 bitov na bod"), sound];
    assert_eq!(of(&state(json!({})), Some(&there)), all);
    let without = of(&with_signal(1, "lost", json!({})), None);
    assert_eq!(without, [line(Bad, "Obraz", "neprichádza"), line(Off, "Zvuk", "nedá sa zistiť")]);
    assert_eq!(comes(&[], Some(&there)), [], "the state is not there yet");
    let gone = comes(&old(arrives(&state(json!({})), Some(&there), None)), Some(&there));
    assert_eq!(gone.len(), 4);
    assert!(gone.iter().all(|line| line.mood == Off && line.is_old), "nobody knows how it goes now");

    let dante = json!({"channels": ["L", "R"], "signal": "lost", "isTaken": true, "silent": 0});
    let out = departs(&state(json!({})), &sent(json!({"dante": dante})), NOW, &at);
    let right = [
        line(Off, "Vysielanie", "nevysiela sa"),
        line(Off, "Záznam", "nenahráva sa"),
        line(Good, "NDI", "ide"),
        line(Bad, "Zvuk do mixu", "nejde"),
    ];
    assert_eq!(goes(&out), right);

    let this = json!({
        "processor": {"percent": 19, "celsius": 86}, "card": {"percent": 27}, "clockLocked": true, "programs": [],
    });
    let this: Computer = serde_json::from_value(this).unwrap();
    let state = state(json!({"recording": {"on": false, "state": "off", "fitsHours": 26}}));
    let right = [
        line(Good, "Hodiny", "v takte"),
        line(Good, "Karta", "27 %"),
        line(Good, "Procesor", "19 %, 86 °C"),
        line(Good, "Disk", "ešte 26 hodín"),
    ];
    assert_eq!(computer(&of_computer(Some(&state), None, false, Some(&this))), right);
}

#[test]
fn each_tone_has_its_colour() {
    assert_eq!([Tone::Calm, Tone::Near, Tone::Bad].map(Tone::class), ["calm", "near", "bad"]);
}
