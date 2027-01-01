//! What people read, in Slovak.

use st_api::{ErrorCode, OutputBack, StreamerApi, Warning};
use wstack_listen::rules::Phase;
use wstack_state::page::Notice;
use wstack_view::rules::Why;

/// What came of something that was asked for.
pub fn notice(notice: Notice<'_, StreamerApi>) -> String {
    let words = match notice {
        Notice::Warned(Warning::NoSignal) => "Do programu išlo niečo bez obrazu",
        Notice::Warned(Warning::Unknown) => "streamer na niečo upozorňuje, ale táto stránka to nepozná",
        Notice::Refused(error) => match error.code {
            ErrorCode::TransitionActive => "Fade ešte ide. Cut ho ukončí hneď.",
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

/// Nothing is known any more of what is not in the state, and all commands go through.
pub const SIGNED_OUT: &str = "Prihlásenie vypršalo, po vysielaní otvor stránku znova";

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

/// How long something has lasted already, such as `4 s`, `12 min` and `1 h 5 min`.
pub fn lasts(ms: u64) -> String {
    let seconds = ms / 1000;
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The word that belongs to a number: for one, for two to four, and for all others.
pub fn plural(count: u64, [one, few, many]: [&'static str; 3]) -> &'static str {
    match count {
        1 => one,
        2..=4 => few,
        _ => many,
    }
}

/// So many pictures were not there, such as `chýbali 3 obrazy`.
pub fn missed(pictures: u64) -> String {
    let verb = plural(pictures, ["chýbal", "chýbali", "chýbalo"]);
    format!("{verb} {pictures} {}", plural(pictures, ["obraz", "obrazy", "obrazov"]))
}

/// What a viewer saw and heard of the output, such as `bez chyby` and `3 zlé obrazy`. Whoever has not looked all the time
/// cannot say that there was no fault.
pub fn output(back: &OutputBack, has_looked: bool) -> String {
    let pictures = back.missing + back.late + back.damaged;
    match pictures {
        0 if back.silent_ms == 0 && has_looked => "bez chyby".into(),
        0 if back.silent_ms == 0 => "chybu nevidno".into(),
        0 => "výpadok zvuku".into(),
        _ => format!("{pictures} {}", plural(pictures, ["zlý obraz", "zlé obrazy", "zlých obrazov"])),
    }
}

/// What was wrong with it, each fault by itself.
pub fn faults(back: &OutputBack) -> Vec<String> {
    let late = plural(back.late, ["meškal", "meškali", "meškalo"]);
    let damaged = plural(back.damaged, ["poškodený bol", "poškodené boli", "poškodených bolo"]);
    let missing = plural(back.missing, ["chýbal", "chýbali", "chýbalo"]);
    let all = [(missing, back.missing), (late, back.late), (damaged, back.damaged)];
    let pictures = all.into_iter().filter(|(_, many)| *many > 0).map(|(verb, many)| format!("{verb} {many}"));
    pictures.chain((back.silent_ms > 0).then(|| format!("chýbalo {}", sound(48 * back.silent_ms)))).collect()
}

/// So many pictures of the output had no time on this computer, which is nothing that a viewer sees.
pub fn unseen(pictures: u64) -> String {
    format!("PGM vynechalo {pictures}, lebo počítač nestíhal")
}

/// How long so many samples of the sound last.
pub fn sound(samples: u64) -> String {
    match samples / 48 {
        0 => "menej než 1 ms zvuku".into(),
        ms @ 1..1000 => format!("{ms} ms zvuku"),
        ms @ 1000..60_000 => format!("{} zvuku", seconds(ms as u32)),
        ms => format!("{} zvuku", lasts(ms)),
    }
}

/// So many times the sound was not there when it had to be heard.
pub fn gaps(times: u64) -> String {
    format!("{times} {}", plural(times, ["výpadok", "výpadky", "výpadkov"]))
}

/// So many times a program ended by itself.
pub fn falls(times: u32) -> String {
    format!("{times} {}", plural(times.into(), ["pád", "pády", "pádov"]))
}

/// So many hours of a recording fit on the disk.
pub fn fits(hours: u32) -> String {
    match hours {
        0 => "menej než hodina".into(),
        _ => format!("ešte {hours} {}", plural(hours.into(), ["hodina", "hodiny", "hodín"])),
    }
}

/// So many kbit in a second, such as `19,3 Mbit/s`.
pub fn rate(kbit: u64) -> String {
    format!("{} Mbit/s", tenths((kbit + 50) / 100))
}

/// Parts of pictures that were asked for again.
pub fn parts(count: u64) -> String {
    format!("{count} {}", plural(count, ["časť", "časti", "častí"]))
}

/// So many bytes, such as `8,3 GB`.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        1_000_000_000..100_000_000_000 => format!("{} GB", tenths(bytes / 100_000_000)),
        _ => format!("{} GB", bytes / 1_000_000_000),
    }
}

/// With its first letter large, to stand at the beginning.
pub fn upper(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn tenths(tenths: u64) -> String {
    format!("{},{}", tenths / 10, tenths % 10)
}

/// A moment by the clock on the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub day: u32,
    pub month: u32,
    pub hours: u32,
    pub minutes: u32,
}

/// Such as `8:52`, and with the day when that is not today: `29. 12. o 8:52`.
pub fn moment(at: Moment, today: Moment) -> String {
    let Moment { day, month, hours, minutes } = at;
    let time = format!("{hours}:{minutes:02}");
    if (day, month) == (today.day, today.month) { time } else { format!("{day}. {month}. o {time}") }
}

/// The preposition for a moment that has no day.
pub fn on(moment: &str) -> String {
    if moment.contains(' ') { moment.into() } else { format!("o {moment}") }
}

/// All that is counted since then.
pub fn since_start(moment: &str) -> String {
    format!("od štartu {}", on(moment))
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

/// The same for what goes out, which comes from another program.
pub fn no_output(why: Why, detail: &str, is_long: bool) -> Option<String> {
    match why {
        Why::NoProgram => Some("Kontrola výstupu na počítači nie je spustená".into()),
        Why::NoWriter => Some("Výstup sa nevracia".into()),
        _ => no_picture(why, detail, is_long),
    }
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
