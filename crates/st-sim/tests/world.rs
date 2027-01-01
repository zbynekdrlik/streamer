//! The pretended surroundings with the real rules.

use jiff::tz::TimeZone;
use st_api::{
    AlertCode, Command, NdiOutput, OnAir, OnArgs, Outputs, PictureInput, PicturesMade, PreviewArgs, Resends,
    Settings, Signal, SoundInput, SourceId, State, Switch, Writing,
};
use st_beside::back::{Comes, Counts as Faults};
use st_core::{News, Now, Setup, Streamer, Wanted};
use st_desk::Counts;
use st_sim::{Missing, Pretended, Trouble, World};

struct Bench {
    streamer: Streamer,
    world: World,
    now: Now,
}

impl Bench {
    fn new() -> Self {
        // 29.12.2026 17:00:00 in Bratislava
        let now = Now { wall_ms: 1_798_560_000_000, run_ms: 50 };
        let setup = Setup {
            version: "0".into(),
            box_name: "sim".into(),
            settings: Settings { fade_ms: 0, ..Settings::default() },
            people: vec!["deck".into()],
        };
        let world = World::new("stream-snv", TimeZone::get("Europe/Bratislava").unwrap(), now);
        let mut bench = Self { streamer: Streamer::new(setup, Wanted::default(), now), world, now };
        bench.wait(0);
        bench
    }

    /// Time goes on in steps of 100 ms.
    fn wait(&mut self, ms: u64) -> &mut Self {
        for step in 0..=ms / 100 {
            if step > 0 {
                self.now = Now { wall_ms: self.now.wall_ms + 100, run_ms: self.now.run_ms + 100 };
            }
            self.streamer.step(self.now);
            for news in self.world.follow(&self.streamer.wanted(), self.now) {
                self.streamer.hear(news, self.now);
            }
        }
        self
    }

    fn pretend(&mut self, pretended: Pretended) -> &mut Self {
        self.world.pretend(pretended, self.now);
        self.wait(0)
    }

    fn broadcast(&mut self, on: bool) -> &mut Self {
        let command = Command::Broadcast(OnArgs { on: Switch::Set(on) });
        self.streamer.apply(&command, "deck", self.now).unwrap();
        self.wait(0)
    }

    fn record(&mut self, on: bool) -> &mut Self {
        let command = Command::Recording(OnArgs { on: Switch::Set(on) });
        self.streamer.apply(&command, "deck", self.now).unwrap();
        self.wait(0)
    }

    fn state(&self) -> &State {
        self.streamer.state()
    }

    fn picture(&self) -> PictureInput {
        self.world.inputs().picture.unwrap()
    }

    fn sound(&self) -> SoundInput {
        self.world.inputs().sound.unwrap()
    }

    fn on_air(&self) -> OnAir {
        self.state().broadcast.state
    }

    fn tape(&self) -> (Writing, Option<&str>) {
        (self.state().recording.state, self.state().recording.file.as_deref())
    }
}

#[test]
fn all_pictures_are_there_until_one_is_lost() {
    let mut bench = Bench::new();
    assert!(bench.state().sources.iter().all(|source| source.signal == Signal::Ok));
    assert_eq!(bench.state().alerts, []);
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Lost));
    let lost: Vec<_> =
        bench.state().sources.iter().filter(|s| s.signal != Signal::Ok).map(|s| s.id).collect();
    assert_eq!(lost, [SourceId::Pro]);
    let rev = bench.wait(1_000).state().rev;
    assert_eq!(bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Ok)).state().rev, rev + 1);
}

/// As with the real one: it says so by itself, and with its address it is again as a test has it.
#[test]
fn a_page_without_an_address_gives_no_picture() {
    let mut bench = Bench::new();
    let signals = |bench: &mut Bench, are| {
        bench.world.pages(are);
        let state = bench.wait(0).state();
        [SourceId::Pre, SourceId::Post].map(|id| state.sources.iter().find(|s| s.id == id).unwrap().signal)
    };
    assert_eq!(signals(&mut bench, [true, true]), [Signal::Ok; 2]);
    assert_eq!(signals(&mut bench, [true, false]), [Signal::Ok, Signal::Off]);
    bench.pretend(Pretended::Signal(SourceId::Post, Signal::Lost));
    assert_eq!(signals(&mut bench, [false, false]), [Signal::Off; 2]);
    assert_eq!(signals(&mut bench, [true, true]), [Signal::Ok, Signal::Lost]);
    let rev = bench.state().rev;
    signals(&mut bench, [true, true]);
    assert_eq!(bench.state().rev, rev);
}

#[test]
fn a_broadcast_is_live_a_moment_later() {
    let mut bench = Bench::new();
    assert_eq!(bench.broadcast(true).on_air(), OnAir::Connecting);
    assert_eq!(bench.wait(200).on_air(), OnAir::Connecting);
    assert_eq!(bench.wait(100).on_air(), OnAir::Live);
    assert_eq!(bench.broadcast(false).on_air(), OnAir::Off);
    assert_eq!(bench.broadcast(true).on_air(), OnAir::Connecting, "the next one begins anew");
    assert_eq!(bench.wait(300).on_air(), OnAir::Live);
}

#[test]
fn an_outage_begins_and_ends() {
    let mut bench = Bench::new();
    bench.broadcast(true).wait(300).pretend(Pretended::Restreamer(false));
    assert_eq!((bench.on_air(), bench.state().alerts.len()), (OnAir::Retrying, 1));
    bench.wait(5_000).pretend(Pretended::Restreamer(true));
    assert_eq!(bench.on_air(), OnAir::Retrying);
    assert_eq!(bench.wait(200).on_air(), OnAir::Retrying);
    bench.wait(100);
    assert_eq!((bench.on_air(), bench.state().alerts.len()), (OnAir::Live, 0));
}

/// The old one ended and the new one began between two looks, as when somebody presses twice.
#[test]
fn a_new_broadcast_is_not_taken_for_the_old_one() {
    let mut bench = Bench::new();
    bench.broadcast(true).wait(300);
    for on in [false, true] {
        let command = Command::Broadcast(OnArgs { on: Switch::Set(on) });
        bench.streamer.apply(&command, "deck", bench.now).unwrap();
    }
    assert_eq!(bench.wait(0).on_air(), OnAir::Connecting);
    assert_eq!(bench.wait(300).on_air(), OnAir::Live);
}

#[test]
fn a_recording_has_the_time_of_its_beginning_for_a_name() {
    let mut bench = Bench::new();
    let finished = |bench: &Bench| bench.state().recording.finished.clone();
    assert_eq!(bench.record(true).tape(), (Writing::Writing, Some("2026-12-29 17-00-00.mkv")));
    assert_eq!(finished(&bench), None);
    let rev = bench.state().rev;
    assert_eq!(bench.wait(5_000).state().rev, rev, "it is told once");
    bench.pretend(Pretended::Disk(false));
    assert_eq!((bench.tape(), bench.state().alerts.len()), ((Writing::Failed, None), 1));
    bench.wait(5_000).pretend(Pretended::Disk(true));
    assert_eq!(bench.tape(), (Writing::Writing, Some("2026-12-29 17-00-10.mkv")));
    let first = Some("/recordings/2026-12-29 17-00-10.mkv".into());
    assert_eq!(finished(bench.record(false).wait(2_000)), first);
    bench.record(true);
    assert_eq!(bench.tape(), (Writing::Writing, Some("2026-12-29 17-00-12.mkv")));
    assert_eq!(finished(&bench), first, "the next one is not complete yet");
    // Off and on again before the world looks.
    bench.now = Now { wall_ms: bench.now.wall_ms + 1_000, run_ms: bench.now.run_ms + 1_000 };
    for on in [false, true] {
        let command = Command::Recording(OnArgs { on: Switch::Set(on) });
        bench.streamer.apply(&command, "deck", bench.now).unwrap();
    }
    assert_eq!(bench.wait(0).tape(), (Writing::Writing, Some("2026-12-29 17-00-13.mkv")));
    assert_eq!(finished(&bench).unwrap(), "/recordings/2026-12-29 17-00-12.mkv");
    // One that could not be written leaves nothing.
    bench.pretend(Pretended::Disk(false)).record(false);
    assert_eq!(finished(&bench).unwrap(), "/recordings/2026-12-29 17-00-12.mkv");
}

#[test]
fn the_pictures_of_the_strih_are_counted() {
    let mut bench = Bench::new();
    assert_eq!(bench.world.inputs().since_ms, 1_798_560_000_000);
    let counts = |bench: &Bench| {
        let p = bench.picture();
        (p.signal, p.received, p.shown, p.repeated, p.dropped, p.lost)
    };
    assert_eq!(bench.picture().from, "strih-snv");
    assert_eq!(bench.picture().resends, Some(Resends { resend_hold_ms: 800, ..Resends::default() }));
    assert_eq!(counts(&bench), (Signal::Ok, 0, 0, 0, 0, Some(0)));
    bench.wait(2_000);
    assert_eq!(counts(&bench), (Signal::Ok, 60, 60, 0, 0, Some(0)));
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Late)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Late, 90, 60, 30, 30, Some(0)));
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Lost)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Lost, 90, 60, 60, 30, Some(0)));
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Ok)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 120, 90, 60, 30, Some(30)), "the next one says what is missing");
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Off)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Off, 120, 90, 60, 30, Some(30)));
    bench.pretend(Pretended::Signal(SourceId::Pro, Signal::Ok));
    bench.pretend(Pretended::Signal(SourceId::Post, Signal::Lost)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 150, 120, 60, 30, Some(30)), "POST does not come from the strih");
    let three = Pretended::Missing(Missing { pictures: 3, ..Missing::default() });
    bench.pretend(three.clone()).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 177, 147, 63, 30, Some(33)), "those are three of the thirty");
    bench.pretend(three).pretend(Pretended::Signal(SourceId::Pro, Signal::Late)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Late, 204, 147, 93, 57, Some(36)));
    assert_eq!((bench.sound().lost, bench.sound().signal), (0, Signal::Ok));
}

#[test]
fn silence_and_pictures_that_are_missing_again_are_told() {
    let mut bench = Bench::new();
    let told = |bench: &Bench| bench.state().alerts.iter().map(|it| it.code).collect::<Vec<_>>();
    let pro = Command::Preview(PreviewArgs { source: SourceId::Pro });
    bench.streamer.apply(&pro, "deck", bench.now).unwrap();
    let sound = |signal| Pretended::Missing(Missing { sound: Some(signal), ..Missing::default() });
    assert_eq!(told(bench.pretend(sound(Signal::Lost))), [AlertCode::NoSound]);
    assert_eq!(told(bench.pretend(sound(Signal::Ok))), []);
    let left_out = Pretended::Trouble(Trouble { left_out: 1, ..Trouble::default() });
    assert_eq!(told(bench.pretend(left_out.clone()).wait(2_000)), []);
    assert_eq!(told(bench.pretend(left_out).wait(2_000)), [AlertCode::PicturesMissing]);
    assert_eq!(told(bench.wait(60_000)), []);
}

#[test]
fn the_sound_of_the_strih_is_counted() {
    let mut bench = Bench::new();
    let counts = |bench: &Bench| {
        let s = bench.sound();
        (s.signal, s.packets, s.lost)
    };
    bench.wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 3_000, 0));
    let missing = Missing { samples: 480, ..Missing::default() };
    bench.pretend(Pretended::Missing(missing)).pretend(Pretended::Missing(missing)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 5_940, 960), "a packet has 16 of them");
    let silent = Missing { sound: Some(Signal::Lost), ..Missing::default() };
    bench.pretend(Pretended::Missing(silent)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Lost, 5_940, 48_960), "all the time without sound is lost");
    let back = Missing { sound: Some(Signal::Ok), ..Missing::default() };
    bench.pretend(Pretended::Missing(back)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Ok, 8_940, 48_960));
    let off = Missing { sound: Some(Signal::Off), ..Missing::default() };
    bench.pretend(Pretended::Missing(off)).wait(1_000);
    assert_eq!(counts(&bench), (Signal::Off, 8_940, 48_960));
    assert_eq!(bench.picture().lost, Some(0));
}

#[test]
fn how_much_fits_is_news_once() {
    let now = Now { wall_ms: 1_798_560_000_000, run_ms: 50 };
    let mut world = World::new("stream-snv", TimeZone::UTC, now);
    let mut said = || {
        let news = world.follow(&Wanted::default(), now);
        let hours = news.into_iter().filter_map(|it| if let News::Room(hours) = it { hours } else { None });
        hours.collect::<Vec<_>>()
    };
    assert_eq!([said(), said(), said()], [vec![40], vec![], vec![]]);
    world.pretend(Pretended::Room(3), now);
    let said = |world: &mut World| world.follow(&Wanted::default(), now).len();
    assert_eq!([said(&mut world), said(&mut world)], [1, 0]);
}

#[test]
fn what_goes_out_is_counted() {
    /// 19.32 Mbit.
    const SECOND: u64 = 2_415_000;
    let mut bench = Bench::new();
    let outputs = |bench: &Bench| -> Outputs { bench.world.outputs() };
    let new = outputs(&bench);
    assert_eq!(new.since_ms, 1_798_560_000_000);
    assert_eq!((new.broadcast.width, new.broadcast.height, new.broadcast.bytes), (3840, 2160, 0));
    assert_eq!(
        (new.recording.bytes, new.recording.free_bytes),
        (None, Some(40 * 3600 * SECOND + 5_000_000_000))
    );
    let ndi = NdiOutput { name: "STREAM-SNV (stream)".into(), signal: Signal::Ok, receivers: 2, error: None };
    assert_eq!(new.ndi, Some(ndi.clone()));

    bench.wait(1_000);
    let well = PicturesMade { made: 30, takes_ms: Some(21), ..PicturesMade::default() };
    assert_eq!((outputs(&bench).pictures, outputs(&bench).broadcast.bytes), (well, 0), "nobody takes it yet");
    bench.broadcast(true).wait(300).record(true).wait(2_000);
    let now = outputs(&bench);
    // The step in which restreamer takes it is in it too.
    let step = SECOND / 10;
    assert_eq!((now.broadcast.bytes, now.recording.bytes), (2 * SECOND + step, Some(2 * SECOND)));
    bench.pretend(Pretended::Disk(false)).wait(1_000).pretend(Pretended::Disk(true)).wait(1_000);
    let now = outputs(&bench);
    assert_eq!(
        (now.broadcast.bytes, now.recording.bytes),
        (4 * SECOND + step, Some(SECOND)),
        "it is a new file"
    );
    bench.record(false);
    assert_eq!(outputs(&bench).recording.bytes, None);

    let before = outputs(&bench).pictures;
    let lost = NdiOutput { signal: Signal::Lost, error: Some("no nstack".into()), ..ndi };
    let trouble = Trouble { late: 4, left_out: 3, ndi: Some(Some(lost.clone())), ..Trouble::default() };
    bench.pretend(Pretended::Trouble(trouble)).wait(1_000);
    let now = outputs(&bench);
    let (made, wall_ms) = (before.made + 27, bench.now.wall_ms);
    let pictures = PicturesMade { made, late: 4, left_out: 3, left_out_at_ms: Some(wall_ms - 900), ..before };
    assert_eq!((now.pictures, now.ndi), (pictures, Some(lost.clone())));
    bench.pretend(Pretended::Trouble(Trouble::default())).pretend(Pretended::Room(2)).wait(1_000);
    let now = outputs(&bench);
    assert_eq!(now.ndi, Some(lost));
    assert_eq!(now.recording.free_bytes, Some(2 * 3600 * SECOND + 5_000_000_000));
    bench.pretend(Pretended::Trouble(Trouble { ndi: Some(None), ..Trouble::default() }));
    assert_eq!(outputs(&bench).ndi, None);
}

#[test]
fn only_a_picture_that_comes_has_a_quality() {
    let mut bench = Bench::new();
    let mut quality = |signal| {
        bench.pretend(Pretended::Signal(SourceId::Pro, signal)).wait(1_000);
        bench.world.inputs().picture.unwrap().quality.map(|it| (it.bits_per_pixel, it.lowest_in_hour))
    };
    assert_eq!([Signal::Ok, Signal::Lost].map(&mut quality), [Some((8, 8)), None]);
}

#[test]
fn the_last_minute_is_told_second_by_second() {
    let mut bench = Bench::new();
    bench.wait(61_500);
    bench.pretend(Pretended::Trouble(Trouble { left_out: 2, ..Trouble::default() })).wait(2_000);
    let seconds = bench.world.outputs().seconds;
    assert_eq!(seconds.len(), 60);
    assert_eq!(seconds.iter().map(|second| second.left_out).sum::<u32>(), 2);
    // Two pictures fewer have fewer bits.
    let kbit: Vec<_> = seconds.iter().filter(|second| second.left_out == 0).map(|it| it.kbit).collect();
    assert!(kbit.iter().all(|kbit| *kbit == 18_999), "{kbit:?}");
    // It goes on, so that the graph can be seen to move.
    let longest: Vec<_> = seconds.iter().map(|second| second.longest_ms).collect();
    let begins = [21, 23, 22, 26, 21].iter().cycle().take(65).copied().collect::<Vec<_>>();
    assert!(begins.windows(60).any(|right| right == longest), "{longest:?}");
}

#[test]
fn only_a_connection_that_is_lost_is_an_outage() {
    let mut bench = Bench::new();
    bench.broadcast(true).wait(1_000).broadcast(false).wait(1_000).broadcast(true).wait(1_000);
    assert_eq!(bench.world.outputs().broadcast.outages, 0);
    for is_up in [false, true, false] {
        bench.pretend(Pretended::Restreamer(is_up)).wait(1_000);
    }
    assert_eq!(bench.world.outputs().broadcast.outages, 2);
}

#[test]
fn no_picture_comes_back_in_an_outage() {
    let mut bench = Bench::new();
    let came = |bench: &mut Bench| {
        let before = bench.world.back(0, Vec::new).counts.pictures;
        bench.wait(1_000);
        bench.world.back(0, Vec::new).counts.pictures - before
    };
    assert_eq!(came(&mut bench), 30, "what the encoders write");
    bench.broadcast(true).wait(1_000);
    assert_eq!(came(&mut bench), 30);
    bench.pretend(Pretended::Restreamer(false)).wait(1_000);
    assert_eq!(came(&mut bench), 0);
}

#[test]
fn the_output_comes_back_from_where_it_goes() {
    let mut bench = Bench::new();
    let comes = |bench: &Bench| {
        let back = bench.world.back(0, || vec![[0.5; 2]; 3]);
        assert_eq!(back.sound.len(), if back.comes == Comes::No { 0 } else { 3 });
        back.comes
    };
    assert_eq!(comes(bench.wait(1_000)), Comes::FromEngine);
    assert_eq!(comes(bench.broadcast(true).wait(5_000)), Comes::FromRestreamer);
    assert_eq!(comes(bench.pretend(Pretended::Restreamer(false)).wait(5_000)), Comes::No);
    // It is there again, and the broadcast is not yet.
    bench.pretend(Pretended::Restreamer(true));
    assert_eq!(comes(&bench), Comes::FromEngine);
    assert_eq!(comes(bench.wait(5_000)), Comes::FromRestreamer);
    assert_eq!(comes(bench.broadcast(false).wait(1_000)), Comes::FromEngine);
}

#[test]
fn a_fault_of_the_output_has_its_time() {
    let mut bench = Bench::new();
    let back = |bench: &Bench| {
        let back = bench.world.back(5, Vec::new);
        assert_eq!(back.at_ns, 5);
        (back.counts.faults(), back.fault_at_ms, back.unseen_at_ms)
    };
    assert_eq!(back(&bench), (0, 0, 0));
    let at = bench.wait(3_000).now.wall_ms;
    let faults = Faults { missing: 2, silent: 480, ..Faults::default() };
    bench.pretend(Pretended::Trouble(Trouble { back: faults, ..Trouble::default() }));
    assert_eq!(back(&bench), (12, at, 0));
    bench.wait(1_000).pretend(Pretended::Trouble(Trouble { late: 1, ..Trouble::default() }));
    assert_eq!(back(&bench), (12, at, 0));
    let unseen = Faults { unseen: 3, ..Faults::default() };
    bench.pretend(Pretended::Trouble(Trouble { back: unseen, ..Trouble::default() }));
    assert_eq!(back(&bench), (12, at, at + 1_000));
}
