//! What people read, in Slovak.

use st_api::{ErrorCode, StreamerApi, Warning};
use wstack_listen::rules::Phase;
use wstack_state::page::Notice;
use wstack_view::rules::Why;

/// What came of something that was asked for.
pub fn notice(notice: Notice<'_, StreamerApi>) -> String {
    let words = match notice {
        Notice::Warned(Warning::NoSignal) => "Do programu išlo niečo bez obrazu",
        Notice::Warned(Warning::Unknown) => "streamer na niečo upozorňuje, ale táto stránka to nepozná",
        Notice::Refused(error) => match error.code {
            ErrorCode::TransitionActive => "Prelínačka ešte ide. Strih ju ukončí hneď.",
            ErrorCode::InService => "Teraz sa vysiela, TEST sa nedá použiť.",
            ErrorCode::PeopleOnly => "Táto stránka nesmie meniť program.",
            // It may have been done all the same.
            ErrorCode::Unavailable => {
                "streamer neodpovedal. Najprv sa pozri, či sa to nestalo, až potom to skús znova."
            }
            _ => return format!("Nedá sa to urobiť: {}", error.message),
        },
    };
    words.into()
}

/// While nothing came yet.
pub fn waiting(is_off: bool) -> &'static str {
    match is_off {
        true => "streamer je vypnutý. Keď sa zapne, ovládanie sa tu ukáže samo.",
        false => "Pripájam sa k streameru…",
    }
}

/// Over the last state that came.
pub fn lost(is_off: bool) -> &'static str {
    match is_off {
        true => "streamer je vypnutý",
        false => "Bez spojenia so streamerom",
    }
}

/// How long it takes, such as `2 s` and `1,5 s`.
pub fn seconds(ms: u32) -> String {
    let tenths = (ms + 50) / 100;
    match tenths % 10 {
        0 => format!("{} s", tenths / 10),
        part => format!("{},{part} s", tenths / 10),
    }
}

/// How long it runs, such as `1:23:45`.
pub fn length(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

pub fn ends_in(ms: u64) -> String {
    format!("skončí sa o {} s", ms.div_ceil(1000))
}

/// A loudness, such as `−18,4`.
pub fn lufs(lufs: Option<f64>) -> String {
    lufs.map_or_else(|| "–".into(), |lufs| format!("{lufs:.1}").replace('-', "−").replace('.', ","))
}

/// Why there is no live picture. `None` when there is nothing to tell: it comes in a moment. `is_long` when it should
/// have come already.
pub fn no_picture(why: Why, detail: &str, is_long: bool) -> Option<String> {
    let words = match why {
        Why::Connecting | Why::Starting if is_long => "Na živý obraz sa stále čaká",
        Why::Connecting | Why::Starting => return None,
        Why::NotThere | Why::Off => "Tento streamer nedáva živý obraz",
        Why::NotSecure => "Živý obraz ide len na adrese, ktorá sa začína https://",
        Why::NoDecoder => "Tento prehliadač nevie ukázať živý obraz, treba novší",
        Why::NotThisCodec => "Tento prehliadač nevie rozbaliť živý obraz",
        Why::OtherVersion => "Stránka je z inej verzie, treba ju načítať znova",
        Why::NoServer => "Živý obraz neprichádza, skúša sa to znova",
        Why::NotLoggedIn => "Na živý obraz sa treba znova prihlásiť",
        Why::NoProgram => "Živý obraz na počítači nie je spustený",
        Why::NoWriter => "streamer teraz živý obraz nedáva",
        Why::Refused => return Some(format!("Živý obraz sa nedá ukázať: {detail}")),
        Why::Stalled => "Živý obraz stojí",
    };
    Some(words.into())
}

/// Why nothing is heard in this browser. `None` while it plays or begins to.
pub fn unheard(phase: &Phase) -> Option<String> {
    let words = match phase {
        Phase::Off | Phase::Opening | Phase::Playing => return None,
        Phase::Silent(why) | Phase::Ended(why) => return Some(why.clone()),
        Phase::Lost => "Počúvanie vypadlo, skúša sa to znova",
        Phase::Stopped => "Prehliadač zvuk zastavil. Ťukni kamkoľvek na stránku.",
        Phase::Fault => "Prehliadač zvuk neprehral. Vypni počúvanie a zapni ho znova.",
        Phase::TooOld => "Tento prehliadač je na počúvanie starý, treba novší",
        Phase::NotSecure => "Počúvať sa dá len na adrese, ktorá sa začína https://",
        Phase::NotPlayable => "Tento prehliadač zvuk zo streamera neprehrá, treba iný",
        Phase::NoServer => "streamer zvuk nedáva. Skús to znova o chvíľu.",
    };
    Some(words.into())
}
