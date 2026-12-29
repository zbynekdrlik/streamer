use st_api::SourceId::{Post, Pre, Pro};
use st_api::{AlertCode, Signal, SourceId};
use st_core::{News, Setup, Streamer, Wanted};

use crate::{Bench, broadcast, cut_to, record, setup};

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

#[test]
fn an_outage_and_a_recording_that_fails_are_told() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true)).deck(&record(true)).hear(News::Connected(true));
    bench.hear(News::Connected(false)).hear(News::NotRecorded);
    assert_eq!(alerts(&bench), [(AlertCode::BroadcastDown, None), (AlertCode::RecordingFailed, None)]);
    bench.hear(News::Connected(true)).hear(News::Recorded("a.mkv".into()));
    assert_eq!(alerts(&bench), []);
}

#[test]
fn a_new_streamer_has_heard_of_no_picture() {
    let streamer = Streamer::new(Setup { fade_ms: 500, ..setup() }, Wanted::default(), 5);
    let state = streamer.state();
    assert_eq!((state.api, state.rev, state.at_ms, state.fade_ms), (1, 0, 5, 500));
    assert_eq!((state.version.as_str(), state.box_name.as_str()), ("0.1.0", "stream-snv"));
    let sources: Vec<_> = state.sources.iter().map(|s| (s.name.as_str(), s.signal)).collect();
    assert_eq!(sources, ["PRE", "PRO", "POST", "TEST"].map(|name| (name, Signal::Off)));
    assert_eq!(state.alerts.len(), 2);
}
