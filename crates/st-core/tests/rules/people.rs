//! "nemas ti nikdy v stream obs davat do programu scenu PRO" (the owner, 27.9.2026): it holds here for every tool, on
//! the air and in the preview.

use st_api::SourceId::{Post, Pre, Pro, Test};
use st_api::{Command, ErrorCode, OnArgs, Settings, Switch, TransitionKind};
use st_core::{Refused, Setup, Streamer, Wanted};

use crate::{Bench, DECK, PAGE, TOOL, broadcast, cut_to, fade_to, preview, record, setup, take};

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

/// A person has just gone from PRO to POST, and it still fades.
#[test]
fn no_tool_cuts_into_a_fade_from_pro() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Pro)).deck(&fade_to(Post)).deck(&preview(Pre));
    assert_eq!(bench.ask(TOOL, &cut_to(Post)), Err(Refused::PeopleOnly), "it would end the fade");
    bench.ask(TOOL, &preview(Pre)).unwrap();
    assert_eq!(bench.ask(TOOL, &cut_to(Test)), Err(Refused::PeopleOnly));
    bench.wait(2_000).ask(TOOL, &cut_to(Test)).unwrap();
}

#[test]
fn no_tool_changes_what_people_broadcast_or_record() {
    for running in [broadcast(true), record(true)] {
        let mut bench = Bench::new();
        bench.deck(&running);
        for command in [preview(Post), cut_to(Post), cut_to(Test), take(TransitionKind::Cut)] {
            assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{running:?} {command:?}");
        }
        assert_eq!(bench.both(), (Pre, Pro));
    }
}

#[test]
fn no_tool_begins_or_ends_anything_but_a_test() {
    let toggle = OnArgs { on: Switch::TOGGLE };
    for program in [Pre, Pro, Post] {
        let mut bench = Bench::new();
        bench.deck(&cut_to(program));
        for command in [broadcast(true), record(true), Command::Broadcast(toggle), Command::Recording(toggle)]
        {
            assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{program:?} {command:?}");
        }
        bench.deck(&broadcast(true)).deck(&record(true));
        for command in
            [broadcast(false), record(false), Command::Broadcast(toggle), Command::Recording(toggle)]
        {
            assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{program:?} {command:?}");
        }
        assert!(bench.state().broadcast.on && bench.state().recording.on);
    }
}

/// Otherwise it could cut away from TEST and not end after that what it began.
#[test]
fn a_tool_changes_no_picture_while_its_test_runs() {
    for (begin, end) in [(broadcast(true), broadcast(false)), (record(true), record(false))] {
        let mut bench = Bench::new();
        bench.ask(TOOL, &cut_to(Test)).unwrap();
        bench.ask(TOOL, &begin).unwrap();
        bench.deck(&preview(Pro));
        for command in [cut_to(Post), preview(Post), take(TransitionKind::Cut)] {
            assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{begin:?} {command:?}");
        }
        assert_eq!(bench.both(), (Test, Pro));
        let rev = bench.state().rev;
        for command in [cut_to(Test), fade_to(Test), preview(Test)] {
            assert_eq!(bench.ask(TOOL, &command).unwrap().rev, rev, "the same again: {command:?}");
        }
        assert_eq!(bench.ask(TOOL, &preview(Pro)), Err(Refused::PeopleOnly), "PRO never");
        bench.ask(TOOL, &end).unwrap();
        bench.ask(TOOL, &cut_to(Post)).unwrap();
    }
}

#[test]
fn a_tool_broadcasts_nothing_while_pro_fades_away() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Pro)).deck(&fade_to(Test));
    for command in [broadcast(true), record(true)] {
        assert_eq!(bench.ask(TOOL, &command), Err(Refused::PeopleOnly), "{command:?}");
    }
    bench.wait(2_000).ask(TOOL, &broadcast(true)).unwrap();
}

#[test]
fn a_tool_that_asks_for_what_is_so_already_is_not_refused() {
    let mut bench = Bench::new();
    let rev = bench.state().rev;
    for command in [broadcast(false), record(false)] {
        assert_eq!(bench.ask(TOOL, &command).unwrap().rev, rev);
    }
    bench.deck(&broadcast(true)).deck(&cut_to(Pro));
    let rev = bench.state().rev;
    for command in [broadcast(true), record(true)] {
        assert_eq!(bench.ask(TOOL, &command).unwrap().rev, rev, "{command:?}");
    }
    bench.deck(&cut_to(Post));
    let end = bench.state().recording.ends_at_ms;
    assert_eq!(bench.ask(TOOL, &record(true)), Err(Refused::PeopleOnly), "it would take the end back");
    assert_eq!((end.is_some(), bench.state().recording.ends_at_ms), (true, end));
}

/// After a service POST is on the air and PRO in the preview, and the rig is tested then.
#[test]
fn a_tool_may_test_after_a_service() {
    let mut bench = Bench::new();
    bench.deck(&cut_to(Pro)).deck(&cut_to(Post));
    assert_eq!(bench.both(), (Post, Pro));
    for command in [cut_to(Test), broadcast(true), record(true)] {
        bench.ask(TOOL, &command).unwrap();
    }
    assert_eq!(
        (bench.both(), bench.state().broadcast.on, bench.state().recording.on),
        ((Test, Post), true, true)
    );
    for command in [record(false), broadcast(false), cut_to(Post)] {
        bench.ask(TOOL, &command).unwrap();
    }
    assert_eq!(
        (bench.both(), bench.state().broadcast.on, bench.state().recording.on),
        ((Post, Test), false, false)
    );
}

#[test]
fn test_never_goes_out_during_a_service() {
    let mut bench = Bench::new();
    bench.deck(&preview(Test)).deck(&broadcast(true));
    for client in [DECK, PAGE] {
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

/// `companion,` in the settings is a slip, and must not make everybody without a name a person.
#[test]
fn an_empty_name_in_the_settings_is_nobody() {
    let people = ["", " ", DECK].map(String::from).into();
    let now = Bench::new().now;
    let mut streamer = Streamer::new(Setup { people, ..setup() }, Wanted::default(), now);
    for nobody in ["", " "] {
        assert_eq!(streamer.apply(&preview(Pro), nobody, now), Err(Refused::PeopleOnly), "{nobody:?}");
    }
    assert!(streamer.apply(&preview(Pro), DECK, now).is_ok());
}

/// The next press of the Stream Deck would do something else.
#[test]
fn a_tool_changes_no_settings_while_people_work() {
    let new = Settings { fade_ms: 10_000 };
    let held: [fn(&mut Bench); 4] = [
        |bench| _ = bench.deck(&cut_to(Pro)),
        |bench| _ = bench.deck(&cut_to(Pro)).deck(&fade_to(Post)),
        |bench| _ = bench.deck(&broadcast(true)),
        |bench| _ = bench.deck(&record(true)),
    ];
    for hold in held {
        let mut bench = Bench::new();
        hold(&mut bench);
        let same = bench.streamer.settings();
        for tool in [TOOL, ""] {
            assert_eq!(bench.streamer.change(&new, tool, bench.now), Err(Refused::PeopleOnly));
            assert_eq!(bench.streamer.change(&same, tool, bench.now), Ok(()), "it is so already");
        }
        assert_eq!(bench.state().fade_ms, 2000);
        bench.streamer.change(&new, DECK, bench.now).unwrap();
        assert_eq!(bench.state().fade_ms, 10_000);
    }
    let mut bench = Bench::new();
    bench.streamer.change(&new, TOOL, bench.now).unwrap();
}
