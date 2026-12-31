//! The last minute of the pictures.

use std::time::Duration;

use st_api::Second;
use st_core::Minute;

const FIRST: i64 = 1_800_000_000;

fn second(longest_ms: u32, left_out: u32, kbit: u32) -> Second {
    Second { longest_ms, left_out, kbit }
}

#[test]
fn a_second_has_its_slowest_picture_and_all_its_bits() {
    let mut minute = Minute::default();
    for n in 0..30 {
        let took = Duration::from_micros(if n == 11 { 27_400 } else { 7_000 });
        minute.made(FIRST + n, took, 79_000);
    }
    assert_eq!(minute.seconds(), [], "it is not over");
    minute.made(FIRST + 30, Duration::from_millis(99), 1);
    assert_eq!(minute.seconds(), [second(27, 0, 18_960)]);
}

#[test]
fn a_place_without_a_picture_belongs_to_its_second() {
    let mut minute = Minute::default();
    for n in (0..60).filter(|n| *n != 59) {
        minute.made(FIRST + n, Duration::from_millis(7), 125);
    }
    // The next one says it, when its own second has begun already.
    minute.made(FIRST + 60, Duration::from_millis(7), 125);
    minute.left_out(FIRST + 59);
    assert_eq!(minute.seconds(), [second(7, 0, 30), second(7, 1, 29)]);
}

#[test]
fn only_a_minute_is_kept() {
    let mut minute = Minute::default();
    for n in 0..=70 * 30 {
        minute.made(FIRST + n, Duration::from_millis((n / 30) as u64), 125);
    }
    let seconds = minute.seconds();
    assert_eq!((seconds.len(), seconds[0], seconds[59]), (60, second(10, 0, 30), second(69, 0, 30)));
    // It is long over.
    minute.left_out(FIRST);
    assert_eq!(minute.seconds(), seconds);
}
