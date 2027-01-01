use st_api::{ErrorCode, Warning};
use st_ui::words::{
    Moment, falls, fits, lasts, length, lost, lufs, missed, moment, no_output, no_picture, notice, plural,
    rate, seconds, since_start, size, sound, unheard, waiting,
};
use wstack_listen::rules::Phase;
use wstack_state::ErrorInfo;
use wstack_state::page::Notice;
use wstack_view::rules::Why;

#[test]
fn a_refusal_says_what_to_do() {
    let of = |code| notice(Notice::Refused(&ErrorInfo { code, message: "in English".into() }));
    assert_eq!(of(ErrorCode::TransitionActive), "Fade ešte ide. Cut ho ukončí hneď.");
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
    // What goes out comes from another program, and not at all when it does not come back.
    let output = |why| no_output(why, "why", false).unwrap();
    assert_eq!(output(Why::NoProgram), "Kontrola výstupu na počítači nie je spustená");
    assert_eq!(output(Why::NoWriter), "Výstup sa nevracia");
    assert_eq!([Why::NoDecoder, Why::Refused].map(output), [Why::NoDecoder, Why::Refused].map(said));
    assert_eq!(no_output(Why::Starting, "", false), None);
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

#[test]
fn an_amount_is_written_with_its_word() {
    let ms = [0, 59_999, 60_000, 3_599_999, 3_600_000, 90_061_000];
    assert_eq!(ms.map(lasts), ["0 s", "59 s", "1 min", "59 min", "1 h 0 min", "25 h 1 min"]);
    let hours = |n| plural(n, ["hodina", "hodiny", "hodín"]);
    assert_eq!([0, 1, 2, 4, 5, 22].map(hours), ["hodín", "hodina", "hodiny", "hodiny", "hodín", "hodín"]);
    let right = ["chýbal 1 obraz", "chýbali 4 obrazy", "chýbalo 5 obrazov"];
    assert_eq!([1, 4, 5].map(missed), right);
    assert_eq!([1, 4, 5].map(falls), ["1 pád", "4 pády", "5 pádov"]);
    assert_eq!(
        [0, 1, 3, 26].map(fits),
        ["menej než hodina", "ešte 1 hodina", "ešte 3 hodiny", "ešte 26 hodín"]
    );
    assert_eq!([1, 47].map(sound), ["menej než 1 ms zvuku"; 2]);
    let samples = [48, 47_999, 48_000, 2_879_999, 2_880_000];
    assert_eq!(samples.map(sound), ["1 ms zvuku", "999 ms zvuku", "1 s zvuku", "60 s zvuku", "1 min zvuku"]);
    assert_eq!([0, 19_049, 19_050].map(rate), ["0,0 Mbit/s", "19,0 Mbit/s", "19,1 Mbit/s"]);
    let bytes = [999_999, 999_999_999, 1_000_000_000, 8_399_999_999, 99_999_999_999, 100_000_000_000];
    assert_eq!(bytes.map(size), ["0 MB", "999 MB", "1,0 GB", "8,3 GB", "99,9 GB", "100 GB"]);
}

#[test]
fn a_moment_has_its_day_only_when_that_is_not_today() {
    let at = |day, month, hours, minutes| Moment { day, month, hours, minutes };
    let today = at(30, 12, 23, 59);
    assert_eq!(moment(at(30, 12, 8, 5), today), "8:05");
    assert_eq!(moment(at(29, 12, 8, 52), today), "29. 12. o 8:52");
    assert_eq!(moment(at(30, 11, 0, 0), today), "30. 11. o 0:00");
    let started = [at(30, 12, 8, 52), at(29, 12, 8, 52)].map(|it| since_start(&moment(it, today)));
    assert_eq!(started, ["od štartu o 8:52", "od štartu 29. 12. o 8:52"]);
}
