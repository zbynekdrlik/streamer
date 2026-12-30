use st_api::SourceId::{Post, Pre, Pro, Test};
use st_api::{AlertCode, Command, Settings, Signal, SourceId};
use st_core::{News, Now, Setup, Streamer, Wanted};

use crate::{Bench, TOOL, broadcast, cut_to, preview, record, setup};

fn alerts(bench: &Bench) -> Vec<(AlertCode, Option<SourceId>)> {
    bench.state().alerts.iter().map(|alert| (alert.code, alert.source)).collect()
}

#[test]
fn all_is_well() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&cut_to(Pro));
    assert_eq!(alerts(&bench), [], "connecting and starting are no faults");
}

#[test]
fn a_missing_picture_is_told_where_somebody_would_see_it() {
    let mut bench = Bench::new();
    bench.hear(News::Signal(Post, Signal::Lost));
    assert_eq!(alerts(&bench), [], "POST is neither on the air nor next");
    bench.hear(News::Signal(Pre, Signal::Lost)).hear(News::Signal(Pro, Signal::Off));
    assert_eq!(alerts(&bench), [(AlertCode::NoPicture, Some(Pre)), (AlertCode::NoPicture, Some(Pro))]);
    let texts: Vec<_> = bench.state().alerts.iter().map(|alert| alert.text.as_str()).collect();
    assert_eq!(texts, ["PRE nemá obraz (vysiela sa)", "PRO nemá obraz (je v náhľade)"]);
}

/// PRE and POST have their own sound.
#[test]
fn sound_that_does_not_come_is_told_where_somebody_would_miss_it() {
    let mut bench = Bench::new();
    let told = |bench: &Bench| bench.state().alerts.iter().map(|it| it.text.clone()).collect::<Vec<_>>();
    for signal in [Signal::Lost, Signal::Late, Signal::Off] {
        bench.hear(News::Sound(signal));
        assert_eq!(alerts(&bench), [(AlertCode::NoSound, Some(Pro))]);
        assert_eq!(told(&bench), ["PRO nemá zvuk (je v náhľade)"]);
    }
    bench.deck(&cut_to(Pro));
    assert_eq!(told(&bench), ["PRO nemá zvuk (vysiela sa)"]);
    bench.deck(&cut_to(Post)).deck(&preview(Pre));
    assert_eq!(alerts(&bench), [], "PRO is neither on the air nor next");
    bench.deck(&preview(Pro)).hear(News::Sound(Signal::Ok));
    assert_eq!(alerts(&bench), []);
}

/// The bar of the page, the icon and dcontroller have room for one.
#[test]
fn what_the_viewers_do_not_get_is_told_first() {
    let mut bench = Bench::with(Wanted { preview: Pro, is_forgotten: true, ..Wanted::default() });
    bench.hear(News::Signal(Pre, Signal::Lost)).hear(News::Signal(Pro, Signal::Lost));
    bench.hear(News::Sound(Signal::Lost)).hear(News::Room(Some(0))).hear(News::LeftOut);
    bench.wait(1_000).hear(News::LeftOut);
    let before = [
        (AlertCode::Forgotten, None),
        (AlertCode::NoPicture, Some(Pre)),
        (AlertCode::PicturesMissing, None),
        (AlertCode::NoPicture, Some(Pro)),
        (AlertCode::NoSound, Some(Pro)),
        (AlertCode::DiskLow, None),
    ];
    assert_eq!(alerts(&bench), before);
    bench.deck(&broadcast(true)).deck(&record(true)).connected(true).connected(false).recorded(None);
    let down = [(AlertCode::BroadcastDown, None), (AlertCode::RecordingFailed, None)];
    assert_eq!(alerts(&bench), [&down[..], &before[1..]].concat());
}

#[test]
fn pictures_that_are_missing_again_and_again_are_told_for_a_minute() {
    let missing = [(AlertCode::PicturesMissing, None)];
    let mut bench = Bench::new();
    bench.hear(News::LeftOut);
    assert_eq!(alerts(&bench), [], "once is over before anybody reads it");
    bench.wait(60_000).hear(News::LeftOut);
    assert_eq!(alerts(&bench), [], "the one before is long over");
    bench.wait(59_999).hear(News::LeftOut);
    assert_eq!(alerts(&bench), missing);
    assert_eq!(bench.state().alerts[0].text, "Počítač nestíha, opakovane chýbajú obrazy");
    assert_eq!(alerts(bench.wait(59_999)), missing);
    assert_eq!(alerts(bench.wait(1)), []);
}

/// The engine makes up for one stall in steps. It goes on without an end where each picture is left out, and that is no
/// single stall any more.
#[test]
fn one_stall_is_no_alert() {
    let mut bench = Bench::new();
    for _ in 0..4 {
        assert_eq!(alerts(bench.hear(News::LeftOut)), []);
        bench.wait(333);
    }
    assert_eq!(alerts(bench.hear(News::LeftOut)), [(AlertCode::PicturesMissing, None)]);
}

#[test]
fn an_outage_and_a_recording_that_fails_are_told() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&record(true)).connected(true).connected(false).recorded(None);
    assert_eq!(alerts(&bench), [(AlertCode::BroadcastDown, None), (AlertCode::RecordingFailed, None)]);
    bench.connected(true).recorded(Some("a.mkv"));
    assert_eq!(alerts(&bench), []);
    bench.connected(false).deck(&broadcast(false));
    assert_eq!(alerts(&bench), [], "nobody wants it any more");
}

/// restreamer does not run, or streamer began anew in the middle of an outage.
#[test]
fn a_broadcast_that_nobody_takes_is_told_after_ten_seconds() {
    let mut bench = Bench::new();
    assert_eq!(alerts(bench.wait(60_000)), [], "none is wanted");
    bench.deck(&broadcast(true)).connected(false).wait(9_999);
    assert_eq!(alerts(&bench), []);
    let down = [(AlertCode::BroadcastDown, None)];
    assert_eq!(alerts(bench.wait(1)), down);
    let mut again = Bench::with(bench.streamer.wanted());
    assert_eq!(alerts(&again), []);
    assert_eq!(alerts(again.wait(10_000)), down);
    assert_eq!(alerts(again.connected(true)), []);
}

#[test]
fn a_new_streamer_has_heard_of_no_picture() {
    let streamer = Streamer::new(
        Setup { settings: Settings { fade_ms: 500, ..Settings::default() }, ..setup() },
        Wanted::default(),
        Now { wall_ms: 5, run_ms: 9 },
    );
    let state = streamer.state();
    assert_eq!((state.api, state.rev, state.at_ms, state.fade_ms), (1, 0, 5, 500));
    assert_eq!((state.version.as_str(), state.box_name.as_str()), ("0.1.0", "stream-snv"));
    let sources: Vec<_> = state.sources.iter().map(|s| (s.name.as_str(), s.signal)).collect();
    assert_eq!(sources, ["PRE", "PRO", "POST", "TEST"].map(|name| (name, Signal::Off)));
    assert_eq!(state.alerts.len(), 2);
}

/// The file of what was wanted is damaged. PRE is on the air then, and nobody has asked for it.
#[test]
fn a_streamer_that_forgot_says_so_until_a_person_does_something() {
    let mut bench = Bench::with(Wanted { is_forgotten: true, ..Wanted::default() });
    let forgotten = [(AlertCode::Forgotten, None)];
    assert_eq!(alerts(&bench), forgotten);
    bench.ask(TOOL, &preview(Test)).unwrap();
    assert_eq!(alerts(&bench), forgotten, "a tool does not know it either");
    assert!(bench.ask("page", &preview(SourceId::Unknown)).is_err());
    assert_eq!(alerts(&bench), forgotten, "nothing was done");
    bench.deck(&preview(Pro));
    assert_eq!(alerts(&bench), []);
}

#[test]
fn what_does_not_get_to_the_disk_is_told() {
    let mut bench = Bench::new();
    let rev = bench.state().rev;
    bench.hear(News::Kept(true));
    assert_eq!((alerts(&bench).as_slice(), bench.state().rev), ([].as_slice(), rev));
    bench.hear(News::Kept(false)).hear(News::Kept(false));
    assert_eq!((alerts(&bench), bench.state().rev), (vec![(AlertCode::NotKept, None)], rev + 1));
    bench.hear(News::Kept(true));
    assert_eq!(alerts(&bench), []);
}

#[test]
fn settings_that_are_lost_are_told_until_some_are_saved() {
    let mut bench = Bench::new();
    bench.hear(News::SettingsLost).hear(News::Kept(true));
    assert_eq!(alerts(&bench), [(AlertCode::SettingsLost, None)]);
    let same = bench.streamer.settings().clone();
    bench.ask(TOOL, &Command::Settings(same.into())).unwrap();
    assert_eq!(alerts(&bench), []);
}

#[test]
fn it_is_said_before_the_disk_is_full() {
    let mut bench = Bench::new();
    assert_eq!(bench.state().recording.fits_hours, None, "nobody knows it yet");
    let mut told = |hours| {
        bench.hear(News::Room(hours));
        assert_eq!(bench.state().recording.fits_hours, hours);
        let alert = bench.state().alerts.first();
        alert.map(|alert| (alert.code, alert.text.clone()))
    };
    assert_eq!([told(Some(8)), told(None)], [None, None]);
    let few = "Na záznam ostáva miesto už len na 7 h".to_owned();
    assert_eq!(told(Some(7)), Some((AlertCode::DiskLow, few)));
    let none = "Na záznam ostáva menej než hodina, disk je skoro plný alebo chýba".to_owned();
    assert_eq!(told(Some(0)), Some((AlertCode::DiskLow, none)));
}
