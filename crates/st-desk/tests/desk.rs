use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use st_api::SourceId;
use st_core::{Now, Wanted, WantedBroadcast};
use st_desk::{Clock, Memory, Remembered};
use tempfile::TempDir;

fn folder() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state/wanted.json");
    (folder, path)
}

/// In the middle of the `since`th service.
fn service(since: u64) -> Wanted {
    let by = Some("companion".into());
    Wanted {
        program: SourceId::Pro,
        preview: SourceId::Post,
        broadcast: WantedBroadcast { on: true, by, since_ms: Some(since), run: since },
        ..Wanted::default()
    }
}

fn at(run_ms: u64) -> Now {
    Now { wall_ms: 0, run_ms }
}

fn read(path: &Path) -> Remembered {
    Memory::open(path.into()).unwrap().1
}

fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is_so() {
        assert!(began.elapsed() < Duration::from_secs(10), "not so after 10 s: {what}");
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_first_start_remembers_nothing() {
    let (_folder, path) = folder();
    assert_eq!(read(&path), Remembered::Nothing);
    assert!(!path.exists(), "nothing was wanted");
}

#[test]
fn after_a_restart_the_newest_is_there() {
    let (_folder, path) = folder();
    let (mut memory, _) = Memory::open(path.clone()).unwrap();
    for since in 1..=500 {
        memory.keep(service(since), at(since));
    }
    drop(memory);
    assert_eq!(read(&path), Remembered::Wanted(service(500)));
}

#[test]
fn a_change_gets_to_the_disk_at_once() {
    let (_folder, path) = folder();
    let (mut memory, _) = Memory::open(path.clone()).unwrap();
    for since in [1, 2] {
        memory.keep(service(since), at(since));
        until("on the disk", || path.exists() && read(&path) == Remembered::Wanted(service(since)));
        until("told", || !memory.is_behind(at(1_000_000)));
    }
}

#[test]
fn the_same_again_does_not_go_to_the_disk() {
    let (_folder, path) = folder();
    let (mut memory, _) = Memory::open(path.clone()).unwrap();
    memory.keep(service(1), at(0));
    until("on the disk", || path.exists() && !memory.is_behind(at(5_000)));
    fs::remove_file(&path).unwrap();
    memory.keep(service(1), at(0));
    drop(memory);
    assert!(!path.exists());
}

/// The operator hears that it was lost, and what is left of it can be looked at.
#[test]
fn a_damaged_file_is_put_aside() {
    let (_folder, path) = folder();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Of two damaged ones the newer is kept.
    for text in ["{\"program\": \"pr", "another"] {
        fs::write(&path, text).unwrap();
        // Until something else is written it stays lost, also over another start.
        for _ in 0..2 {
            assert_eq!(read(&path), Remembered::Lost);
            assert_eq!(fs::read_to_string(path.with_extension("damaged")).unwrap(), text);
        }
        Memory::open(path.clone()).unwrap().0.keep(service(1), at(0));
        assert_eq!(read(&path), Remembered::Wanted(service(1)));
        assert_eq!(fs::read_to_string(path.with_extension("damaged")).unwrap(), text);
    }
}

/// What is in it may be good, so a new one does not take its place without a trace.
#[test]
fn a_file_that_may_not_be_read_is_put_aside_too() {
    let (_folder, path) = folder();
    Memory::open(path.clone()).unwrap().0.keep(service(1), at(0));
    fs::set_permissions(&path, Permissions::from_mode(0o000)).unwrap();
    let (mut memory, remembered) = Memory::open(path.clone()).unwrap();
    assert_eq!(remembered, Remembered::Lost);
    memory.keep(service(2), at(0));
    drop(memory);
    assert_eq!(read(&path), Remembered::Wanted(service(2)));
    let aside = path.with_extension("damaged");
    fs::set_permissions(&aside, Permissions::from_mode(0o600)).unwrap();
    assert_eq!(read(&aside), Remembered::Wanted(service(1)));
}

#[test]
fn a_file_that_cannot_be_read_is_lost() {
    let (_folder, path) = folder();
    fs::create_dir_all(&path).unwrap();
    assert_eq!(read(&path), Remembered::Lost);
    assert!(path.with_extension("damaged").is_dir(), "a folder has only one name, so it goes away as it is");
    Memory::open(path.clone()).unwrap().0.keep(service(1), at(0));
    assert_eq!(read(&path), Remembered::Wanted(service(1)));
}

/// A file from another version of streamer: what it does not say is as at the first start.
#[test]
fn a_file_may_say_more_or_less() {
    let (_folder, path) = folder();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"program": "post", "preview": "pre", "music": 3}"#).unwrap();
    let wanted = Wanted { program: SourceId::Post, preview: SourceId::Pre, ..Wanted::default() };
    assert_eq!(read(&path), Remembered::Wanted(wanted));
}

#[test]
fn a_disk_that_fails_is_told_and_tried_again() {
    let (folder, path) = folder();
    let state = folder.path().join("state");
    fs::write(&state, "a file where the folder should be").unwrap();
    let (mut memory, _) = Memory::open(path.clone()).unwrap();
    assert!(!memory.is_behind(at(0)));
    memory.keep(service(1), at(0));
    until("told", || memory.is_behind(at(0)));
    memory.keep(service(2), at(0));
    fs::remove_file(&state).unwrap();
    until("told again", || !memory.is_behind(at(0)));
    assert_eq!(read(&path), Remembered::Wanted(service(2)));
}

/// systemd starts streamer again only when it has ended.
#[test]
fn a_disk_that_fails_does_not_hold_up_the_end() {
    let (folder, path) = folder();
    fs::write(folder.path().join("state"), "a file where the folder should be").unwrap();
    let (mut memory, _) = Memory::open(path).unwrap();
    memory.keep(service(1), at(0));
    until("told", || memory.is_behind(at(0)));
    let began = Instant::now();
    drop(memory);
    assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
}

/// Opening the pipe waits until somebody reads it, as a disk that hangs.
#[test]
fn a_disk_that_hangs_holds_up_nobody() {
    let (_folder, path) = folder();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pipe = path.with_extension("new");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (mut memory, _) = Memory::open(path).unwrap();
    let began = Instant::now();
    memory.keep(service(1), at(1_000));
    assert!(!memory.is_behind(at(5_999)));
    assert!(memory.is_behind(at(6_000)));
    memory.keep(service(2), at(6_000));
    assert!(memory.is_behind(at(6_001)), "a newer one does not begin the wait anew");
    assert!(began.elapsed() < Duration::from_secs(1));
    drop(memory);
    assert!(began.elapsed() < Duration::from_secs(5), "the end does not wait for ever");
}

#[test]
fn the_time_goes_on() {
    let clock = Clock::start();
    let first = clock.now();
    sleep(Duration::from_millis(20));
    let then = clock.now();
    assert!(
        first.run_ms < 1_000 && (20..1_000).contains(&(then.run_ms - first.run_ms)),
        "{first:?} {then:?}"
    );
    let (year_2026, year_2100) = (1_767_225_600_000, 4_102_444_800_000);
    assert!((year_2026..year_2100).contains(&first.wall_ms) && then.wall_ms >= first.wall_ms, "{first:?}");
}
