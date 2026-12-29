//! A small broadcast that is played, and a reader of the files.
#![allow(dead_code)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{Encoder, EncoderConfig};
use openh264::formats::{YUVBuffer, YUVSource};
use st_send::{Packet, Picture, Sound};
use st_sound::Aac;
use symphonia_core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia_core::io::MediaSourceStream;
use symphonia_format_mkv::MkvReader;

pub const SIZE: (u32, u32) = (64, 32);

/// The number of the first picture, some time in 2026.
pub const FIRST: i64 = 53_956_800_000;

/// Each picture has another brightness than the one before it.
pub fn grey(slot: i64) -> u8 {
    40 + (slot % 8) as u8 * 20
}

pub struct Played {
    encoder: Encoder,
    aac: Aac,
    /// The next picture.
    slot: i64,
}

impl Played {
    pub fn new() -> Self {
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), EncoderConfig::new()).unwrap();
        Self { encoder, aac: Aac::new(128_000, FIRST * 1600).unwrap(), slot: FIRST }
    }

    pub fn config(&self) -> Vec<u8> {
        self.aac.config().into()
    }

    /// The sound of a slot, which is there first, and its picture.
    pub fn next(&mut self, is_key: bool) -> Vec<Packet> {
        let frames = vec![[0.1; 2]; 1600];
        let sound = self.aac.write(&frames).into_iter().map(|packet| {
            let st_sound::Packet { at, data } = packet.unwrap();
            Packet::Sound(Sound { at, data })
        });
        let mut packets: Vec<_> = sound.collect();
        if is_key {
            self.encoder.force_intra_frame();
        }
        let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
        let planes = [vec![grey(self.slot); width * height], vec![128; width * height / 2]].concat();
        let data = self.encoder.encode(&YUVBuffer::from_vec(planes, width, height)).unwrap().to_vec();
        packets.push(Packet::Picture(Picture { slot: self.slot, is_key, data }));
        self.slot += 1;
        packets
    }

    /// So many slots, with a key picture first and then each `every`.
    pub fn slots(&mut self, count: usize, every: usize) -> Vec<Packet> {
        (0..count).flat_map(|n| self.next(n % every == 0)).collect()
    }
}

/// What is in a file: the time of each picture in ms, with its brightness, and the time of each piece of the sound.
#[derive(Debug)]
pub struct Read {
    pub pictures: Vec<(i64, u8)>,
    pub sound: Vec<i64>,
    /// It was ended as it should be: players find each place at once.
    pub has_index: bool,
}

/// Whether a file was ended. It can be one that is still written.
pub fn has_index(path: &Path) -> bool {
    let bytes = fs::read(path).unwrap();
    let last = |id: [u8; 4]| bytes.windows(4).rposition(|four| four == id);
    // The index comes after the last block. At the beginning only its place is kept.
    last([0x1c, 0x53, 0xbb, 0x6b]) > last([0x1f, 0x43, 0xb6, 0x75])
}

/// Also of a file that was cut.
pub fn read(path: &Path) -> Read {
    let has_index = has_index(path);
    let stream = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut reader = MkvReader::try_new(stream, FormatOptions::default()).unwrap();
    let track = |kind| reader.first_track(kind).map(|track| track.id);
    let (picture, sound) = (track(TrackType::Video).unwrap(), track(TrackType::Audio).unwrap());
    let mut read = Read { pictures: Vec::new(), sound: Vec::new(), has_index };
    let mut decoder = Decoder::new().unwrap();
    while let Ok(Some(packet)) = reader.next_packet() {
        let ms = packet.pts.get();
        if packet.track_id == sound {
            read.sound.push(ms);
            continue;
        }
        assert_eq!(packet.track_id, picture);
        let decoded = decoder.decode(&with_start_codes(&packet.data)).unwrap().expect("a picture");
        assert_eq!(decoded.dimensions(), (SIZE.0 as usize, SIZE.1 as usize));
        read.pictures.push((ms, decoded.y()[0]));
    }
    read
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

/// Whether these are the pictures of the slots `from` to `until`, counted from the first one, with nothing between them
/// missing.
pub fn assert_shows(read: &Read, from: i64, until: i64) {
    assert_eq!(read.pictures.len() as i64, until - from, "{read:?}");
    for (n, (ms, seen)) in (0..).zip(&read.pictures) {
        let right = grey(FIRST + from + n);
        assert_eq!(*ms, n * 100 / 3, "{read:?}");
        assert!(seen.abs_diff(right) <= 6, "{n}: {seen} and not {right}");
    }
}

/// The files of a folder by their names.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.retain(|path| path.extension().is_some_and(|ending| ending == "mkv"));
    files.sort();
    files
}
