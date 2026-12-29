use st_api::{ErrorCode, Warning};
use st_ui::words::{length, lost, lufs, no_picture, notice, seconds, unheard, waiting};
use wstack_listen::rules::Phase;
use wstack_state::ErrorInfo;
use wstack_state::page::Notice;
use wstack_view::rules::Why;

#[test]
fn a_refusal_says_what_to_do() {
    let of = |code| notice(Notice::Refused(&ErrorInfo { code, message: "in English".into() }));
    assert_eq!(of(ErrorCode::TransitionActive), "Prelínačka ešte ide. Strih ju ukončí hneď.");
    assert_eq!(of(ErrorCode::InService), "Teraz sa vysiela, TEST sa nedá použiť.");
    assert_eq!(of(ErrorCode::PeopleOnly), "Táto stránka nesmie meniť program.");
    assert_eq!(
        of(ErrorCode::Unavailable),
        "streamer neodpovedal. Najprv sa pozri, či sa to nestalo, až potom to skús znova."
    );
    assert_eq!(of(ErrorCode::Unknown), "Nedá sa to urobiť: in English");
    assert_eq!(notice(Notice::Warned(&Warning::NoSignal)), "Do programu išlo niečo bez obrazu");
    assert!(notice(Notice::Warned(&Warning::Unknown)).contains("nepozná"));
}

#[test]
fn a_page_without_a_state_says_why() {
    assert_eq!(waiting(false), "Pripájam sa k streameru…");
    assert!(waiting(true).starts_with("streamer je vypnutý."));
    assert_eq!([false, true].map(lost), ["Bez spojenia so streamerom", "streamer je vypnutý"]);
}

#[test]
fn numbers_are_written_as_people_write_them() {
    assert_eq!(
        [0, 500, 1960, 2000, 1449, 1450].map(seconds),
        ["0 s", "0,5 s", "2 s", "2 s", "1,4 s", "1,5 s"]
    );
    assert_eq!(
        [0, 999, 61_000, 3_599_999, 36_061_000].map(length),
        ["0:00:00", "0:00:00", "0:01:01", "0:59:59", "10:01:01"]
    );
    assert_eq!([None, Some(-18.44), Some(0.26)].map(lufs), ["–", "−18,4", "0,3"]);
}

#[test]
fn a_picture_that_is_only_late_is_told_after_a_while() {
    for why in [Why::Connecting, Why::Starting] {
        assert_eq!(no_picture(why, "", false), None);
        assert_eq!(no_picture(why, "", true).unwrap(), "Na živý obraz sa stále čaká");
    }
    let said = |why| no_picture(why, "why", false).unwrap();
    assert_eq!(said(Why::NoServer), no_picture(Why::NoServer, "why", true).unwrap());
    let all = [
        Why::NotSecure,
        Why::NoDecoder,
        Why::OtherVersion,
        Why::NoServer,
        Why::NotLoggedIn,
        Why::NotThere,
        Why::NoProgram,
        Why::NoWriter,
        Why::Refused,
        Why::NotThisCodec,
        Why::Stalled,
    ]
    .map(said);
    for (n, one) in all.iter().enumerate() {
        assert!(!all[..n].contains(one), "{one} is said of two things");
    }
    assert_eq!(said(Why::Refused), "Živý obraz sa nedá ukázať: why");
    assert_eq!(said(Why::Off), said(Why::NotThere));
}

#[test]
fn listening_is_silent_about_what_goes_well() {
    for well in [Phase::Off, Phase::Opening, Phase::Playing] {
        assert_eq!(unheard(&well), None);
    }
    for said in [Phase::Silent("prečo".into()), Phase::Ended("prečo".into())] {
        assert_eq!(unheard(&said).unwrap(), "prečo");
    }
    let all = [
        Phase::Lost,
        Phase::Stopped,
        Phase::Fault,
        Phase::TooOld,
        Phase::NotSecure,
        Phase::NotPlayable,
        Phase::NoServer,
    ];
    let all = all.map(|phase| unheard(&phase).unwrap());
    for (n, one) in all.iter().enumerate() {
        assert!(!all[..n].contains(one), "{one} is said of two things");
    }
}
