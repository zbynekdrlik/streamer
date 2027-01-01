//! The broadcast of streamer in restreamer's own intake.

use std::sync::Arc;
use std::time::Duration;

use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{Encoder, EncoderConfig};
use openh264::formats::{YUVBuffer, YUVSource};
use st_intake::{Intake, Tag};
use st_send::{Connection, Kind, Packet, Picture, Queue, Restreamer, Sound, Tags, Target, broadcast};
use st_sound::Aac;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

/// The number of the first picture, some time in 2026.
const FIRST: i64 = 53_956_800_000;

const SOON: Duration = Duration::from_secs(20);

/// A small broadcast that is played.
struct Played {
    encoder: Encoder,
    aac: Aac,
    slot: i64,
}

impl Played {
    /// From this picture on.
    fn from(slot: i64) -> Self {
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), EncoderConfig::new()).unwrap();
        Self { encoder, aac: Aac::new(320_000, slot * 1600).unwrap(), slot }
    }

    /// The sound of a slot, and its picture. Each has another brightness than the one before it.
    fn next(&mut self, is_key: bool) -> Vec<Packet> {
        let sound = self.aac.write(&vec![[0.1; 2]; 1600]).into_iter().map(|packet| {
            let st_sound::Packet { at, data } = packet.unwrap();
            Packet::Sound(Sound { at, data })
        });
        let mut packets: Vec<_> = sound.collect();
        if is_key {
            self.encoder.force_intra_frame();
        }
        let planes = [vec![grey(self.slot); 64 * 32], vec![128; 64 * 16]].concat();
        let data = self.encoder.encode(&YUVBuffer::from_vec(planes, 64, 32)).unwrap().to_vec();
        packets.push(Packet::Picture(Picture { slot: self.slot, is_key, data }));
        self.slot += 1;
        packets
    }
}

fn grey(slot: i64) -> u8 {
    40 + (slot % 8) as u8 * 20
}

/// Decodes the pictures of a connection and gives the time and the brightness of each one, and the times of the sound.
fn seen(tags: &[Tag], config: &[u8]) -> (Vec<(u32, u8)>, Vec<u32>) {
    let (mut pictures, mut sound) = (Vec::new(), Vec::new());
    let mut decoder = Decoder::new().unwrap();
    for tag in tags {
        match (tag.is_picture, tag.body[1]) {
            // What the decoder has to know. The first set comes after 11 bytes, each one behind its length.
            (true, 0) => {
                let (length, rest) = tag.body[11..].split_first_chunk::<2>().unwrap();
                let (first, second) = rest.split_at(u16::from_be_bytes(*length).into());
                decoder.decode(&[&[0, 0, 1], first, &[0, 0, 1], &second[3..]].concat()).unwrap();
            }
            (true, _) => {
                let decoded = decoder.decode(&with_start_codes(&tag.body[5..])).unwrap().expect("a picture");
                pictures.push((tag.ms, decoded.y()[0]));
            }
            (false, 0) => assert_eq!(&tag.body[2..], config),
            (false, _) => sound.push(tag.ms),
        }
    }
    (pictures, sound)
}

fn with_start_codes(mut units: &[u8]) -> Vec<u8> {
    let mut stream = Vec::new();
    while let Some((length, rest)) = units.split_first_chunk() {
        let (unit, rest) = rest.split_at(u32::from_be_bytes(*length) as usize);
        stream.extend([0, 0, 0, 1]);
        stream.extend(unit);
        units = rest;
    }
    stream
}

/// Two broadcasts, the second right after the first: restreamer may still have the name of the first one then.
#[tokio::test(flavor = "multi_thread")]
async fn a_broadcast_arrives_and_the_next_one_too() {
    let mut intake = Intake::start(Duration::from_secs(600)).await;
    let (queue, (wanted, wants)) = (Arc::<Queue>::default(), watch::channel(None));
    let (tell, mut told) = mpsc::unbounded_channel();
    let restreamer: Restreamer = intake.url().parse().unwrap();
    let mut played = Played::from(FIRST);
    let config = played.aac.config().to_vec();
    tokio::spawn({
        let (queue, config) = (Arc::clone(&queue), config.clone());
        async move {
            let tell = |run, goes_out| tell.send((run, goes_out)).unwrap();
            broadcast(&restreamer, &config, &queue, wants, tell).await;
        }
    });
    tokio::spawn({
        let queue = Arc::clone(&queue);
        async move {
            for n in 0..3000 {
                let is_key = queue.wants_key() || n % 60 == 0;
                played.next(is_key).into_iter().for_each(|packet| queue.put(packet));
                sleep(Duration::from_millis(33)).await;
            }
        }
    });
    for run in [1, 2] {
        wanted.send(Some(run)).unwrap();
        let goes_out = async { while told.recv().await != Some((run, true)) {} };
        timeout(SOON, goes_out).await.expect("it does not go out");
        sleep(Duration::from_secs(1)).await;
    }
    wanted.send(None).unwrap();

    for run in [1, 2] {
        let (pictures, sound) = seen(&intake.file().await, &config);
        assert!(pictures.len() > 30, "{run}: {} pictures", pictures.len());
        // Both begin at 0, and nothing is missing between the first and the last one.
        let first = (0..8).find(|slot| grey(*slot).abs_diff(pictures[0].1) <= 6).unwrap();
        for (n, (ms, brightness)) in (0..).zip(&pictures) {
            assert!(brightness.abs_diff(grey(first + n)) <= 6, "{run}, {n}: {pictures:?}");
            assert_eq!(i64::from(*ms), (n * 100 + 1) / 3, "{run}: {pictures:?}");
        }
        assert!(sound[0] < 22, "{run}: {sound:?}");
        assert!(sound.windows(2).all(|two| (21..=22).contains(&(two[1] - two[0]))), "{run}: {sound:?}");
    }
}

/// RTMP writes the time in another way from 4 hours and 40 minutes on, also between the parts of a large picture.
#[tokio::test]
async fn a_long_broadcast_keeps_its_times() {
    let mut intake = Intake::start(Duration::from_secs(1_000_000)).await;
    let restreamer: Restreamer = intake.url().parse().unwrap();
    let mut played = Played::from(FIRST);
    let mut tags = Tags::new(played.aac.config());
    let mut connection = restreamer.connect().await.unwrap();
    let mut sent = Vec::new();
    let turn = FIRST + 16_777_216 * 3 / 100;
    // The hours between them are not sent. Both ways are there: a time that is large, and a step that is.
    for from in [FIRST, turn - 5, turn + 600_000] {
        played.slot = from;
        for n in 0..10 {
            for packet in played.next(n == 0) {
                // The sound does not know of the hours.
                let Packet::Picture(mut picture) = packet else { continue };
                // Filled up to the size of a real one.
                picture.data.extend([&[0, 0, 1, 12][..], &[0xff; 200_000]].concat());
                for tag in tags.of(&Packet::Picture(picture)) {
                    connection.send(&tag).await.unwrap();
                    sent.push((tag.ms, tag.body));
                }
            }
        }
    }
    sleep(Duration::from_millis(500)).await;
    drop(connection);
    let got: Vec<_> = intake.file().await.into_iter().map(|tag| (tag.ms, tag.body)).collect();
    let times = |tags: &[(u32, Vec<u8>)]| tags.iter().map(|(ms, body)| (*ms, body.len())).collect::<Vec<_>>();
    assert_eq!(times(&got), times(&sent));
    assert!(got == sent, "the bytes are other ones");
    assert!(sent.last().unwrap().0 > 16_777_216);
}

/// What restreamer took in comes back from it, to one who joins in the middle too: first what the decoders have to know,
/// then everything from the last key picture on.
#[tokio::test(flavor = "multi_thread")]
async fn a_broadcast_comes_back_as_it_was_sent() {
    let intake = Intake::start(Duration::from_secs(600)).await;
    let restreamer: Restreamer = intake.url().parse().unwrap();
    // Without a broadcast nothing comes, and it is said at once.
    let nothing = async { restreamer.play().await?.next().await };
    let why = timeout(SOON, nothing).await.expect("it still waits").unwrap_err();
    assert_eq!(why.to_string(), "it was closed");
    let mut played = Played::from(FIRST);
    let mut tags = Tags::new(played.aac.config());
    let mut connection = restreamer.connect().await.unwrap();
    let sends = tokio::spawn(async move {
        let mut sent = Vec::new();
        for n in 0..150 {
            for packet in played.next(n % 30 == 0) {
                for tag in tags.of(&packet) {
                    connection.send(&tag).await.unwrap();
                    sent.push(tag);
                }
            }
            sleep(Duration::from_millis(33)).await;
        }
        sent
    });
    sleep(Duration::from_millis(1500)).await;
    let mut playing = timeout(SOON, restreamer.play()).await.unwrap().unwrap();
    let mut came = Vec::new();
    while let Ok(Ok(tag)) = timeout(Duration::from_secs(3), playing.next()).await {
        came.push(tag);
    }
    let sent = sends.await.unwrap();
    let is_picture = |tag: &&st_send::Tag| tag.kind == Kind::Picture;
    // What the decoder has to know comes first, and after it a key picture.
    let pictures: Vec<_> = came.iter().filter(is_picture).collect();
    assert_eq!(pictures[0].body[..2], [0x17, 0]);
    assert_eq!(pictures[1].body[..2], [0x17, 1]);
    for kind in [Kind::Picture, Kind::Sound] {
        let of = |tags: &[st_send::Tag]| {
            let it = tags.iter().filter(|tag| tag.kind == kind && tag.body[1] == 1);
            it.map(|tag| (tag.ms, tag.body.clone())).collect::<Vec<_>>()
        };
        let (sent, came) = (of(&sent), of(&came));
        assert!(came.len() > sent.len() / 2, "{kind:?}: {} of {}", came.len(), sent.len());
        assert!(sent.ends_with(&came), "{kind:?}: something else came back");
    }
}
