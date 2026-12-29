//! "nemas ti nikdy v stream obs davat do programu scenu PRO" (the owner, 27.9.2026): it holds here for every tool, on
//! the air and in the preview.

use st_api::SourceId::{Post, Pre, Pro, Test};
use st_api::{ErrorCode, TransitionKind};
use st_core::Refused;

use crate::{Bench, DECK, PAGE, TOOL, broadcast, cut_to, fade_to, preview, take};

#[test]
fn no_tool_selects_pro() {
    let mut bench = Bench::new();
    bench.deck(&preview(Post));
    let mut commands = vec![preview(Pro), cut_to(Pro), fade_to(Pro)];
    for tool in [TOOL, "restreamer", "", "Companion", "companion "] {
        for command in &commands {
            let refused = bench.ask(tool, command).unwrap_err();
            assert_eq!(
                (refused, refused.code()),
                (Refused::PeopleOnly, ErrorCode::PeopleOnly),
                "{tool} {command:?}"
            );
        }
    }
    assert_eq!(bench.both(), (Pre, Post));
    bench.deck(&preview(Pro));
    commands = vec![take(TransitionKind::Cut), take(TransitionKind::Fade)];
    for command in &commands {
        assert_eq!(bench.ask(TOOL, command), Err(Refused::PeopleOnly), "{command:?}");
    }
    assert_eq!(bench.both(), (Pre, Pro));
}

#[test]
fn no_tool_takes_pro_off_the_air() {
    let mut bench = Bench::new();
    bench.deck(&take(TransitionKind::Fade));
    for command in [cut_to(Post), preview(Post), take(TransitionKind::Cut), cut_to(Test)] {
        assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{command:?}");
    }
    assert_eq!((bench.both(), bench.state().transition.active), ((Pro, Pre), true));
}

#[test]
fn no_tool_takes_pro_out_of_the_preview_during_a_broadcast() {
    let mut bench = Bench::new();
    bench.deck(&broadcast(true));
    for command in [preview(Post), cut_to(Post)] {
        assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{command:?}");
    }
    assert_eq!(bench.both(), (Pre, Pro));
}

/// After a service POST is on the air and PRO in the preview, and the rig is tested then.
#[test]
fn a_tool_may_test_after_a_service() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Pro)).deck(&cut_to(Post));
    assert_eq!(bench.both(), (Post, Pro));
    bench.ask(TOOL, &cut_to(Test)).unwrap();
    bench.ask(TOOL, &broadcast(true)).unwrap();
    assert_eq!(bench.both(), (Test, Post));
    bench.ask(TOOL, &broadcast(false)).unwrap();
    bench.ask(TOOL, &cut_to(Post)).unwrap();
    assert_eq!(bench.both(), (Post, Test));
}

#[test]
fn test_never_goes_out_during_a_service() {
    let mut bench = Bench::new();
    bench.deck(&preview(Test)).deck(&broadcast(true));
    for client in [DECK, PAGE, TOOL] {
        for command in [preview(Test), cut_to(Test), take(TransitionKind::Cut), take(TransitionKind::Fade)] {
            let refused = bench.ask(client, &command).unwrap_err();
            let expected = (Refused::InService(Pre), ErrorCode::InService);
            assert_eq!((refused, refused.code()), expected, "{client} {command:?}");
        }
    }
    assert_eq!(bench.both(), (Pre, Test));
    bench.deck(&broadcast(false)).deck(&cut_to(Test));
    assert_eq!(bench.both(), (Test, Pre));
}

/// The rig test broadcasts TEST. When a person then begins a service, TEST does not come back.
#[test]
fn a_service_after_a_test_has_no_way_back_to_it() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Test)).deck(&broadcast(true)).deck(&preview(Test)).deck(&cut_to(Pre));
    assert_eq!(bench.both(), (Pre, Test));
    assert_eq!(bench.ask(DECK, &take(TransitionKind::Cut)), Err(Refused::InService(Pre)));
}
