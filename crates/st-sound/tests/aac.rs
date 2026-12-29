//! The packets as another decoder hears them.

use std::f64::consts::TAU;

use st_sound::{Aac, Frame, PICTURE, Packet, RATE};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::Packet as Sent;
use symphonia_core::units::{Duration, Timestamp};

const BITS: u32 = 320_000;
/// Any place that is not 0.
const START: i64 = 1_000_003;

/// Tones that rise, each side with its own, so that no two places sound the same.
fn sweep(samples: usize) -> Vec<Frame> {
    let tone = |n: usize, from: f64, to: f64| {
        let t = n as f64 / f64::from(RATE);
        let whole = samples as f64 / f64::from(RATE);
        (0.4 * (TAU * (from * t + (to - from) * t * t / (2.0 * whole))).sin()) as f32
    };
    (0..samples).map(|n| [tone(n, 200.0, 9_000.0), tone(n, 300.0, 5_000.0)]).collect()
}

fn encode(sound: &[Frame], piece: usize) -> (Aac, Vec<Packet>) {
    let mut aac = Aac::new(BITS, START).unwrap();
    let packets = sound.chunks(piece).flat_map(|piece| aac.write(piece).unwrap()).collect();
    (aac, packets)
}

/// Each packet with what it sounds like.
fn decode(config: &[u8], packets: &[Packet]) -> Vec<(i64, Vec<Frame>)> {
    let mut how = AudioCodecParameters::new();
    how.for_codec(CODEC_ID_AAC).with_extra_data(config.into());
    let mut decoder = AacDecoder::try_new(&how, &AudioDecoderOptions::default()).unwrap();
    let mut hear = |packet: &Packet| {
        let sent = Sent::new(0, Timestamp::ZERO, Duration::ZERO, packet.data.clone());
        let mut samples = Vec::<f32>::new();
        decoder.decode(&sent).unwrap().copy_to_vec_interleaved(&mut samples);
        (packet.at, samples.as_chunks::<2>().0.to_vec())
    };
    packets.iter().map(&mut hear).collect()
}

/// How far the sound is above its difference from what went in, in dB, when it is `shift` samples off.
fn clear(sound: &[Frame], heard: &[(i64, Vec<Frame>)], shift: i64) -> f64 {
    let (mut signal, mut noise) = (0.0, 0.0);
    // The first two packets have only silence or half of the sound.
    for (at, frames) in &heard[2..] {
        for (n, frame) in frames.iter().enumerate() {
            let Some(was) = sound.get((at - START + n as i64 + shift) as usize) else { continue };
            for side in 0..2 {
                signal += f64::from(was[side]).powi(2);
                noise += f64::from(was[side] - frame[side]).powi(2);
            }
        }
    }
    10.0 * (signal / noise).log10()
}

#[test]
fn the_sound_is_where_its_packet_says() {
    let sound = sweep(48_000);
    let (aac, packets) = encode(&sound, PICTURE);
    let places: Vec<_> = packets.iter().map(|packet| packet.at).collect();
    let expected: Vec<_> = (0..48_000 / 1024).map(|n| START - 1024 + n * 1024).collect();
    assert_eq!(places, expected);
    let heard = decode(aac.config(), &packets);
    assert!(heard.iter().all(|(_, frames)| frames.len() == 1024));
    let there = clear(&sound, &heard, 0);
    assert!(there > 40.0, "{there} dB");
    for shift in [-1, 1] {
        let beside = clear(&sound, &heard, shift);
        assert!(beside < 20.0, "{beside} dB {shift} beside");
    }
}

#[test]
fn it_does_not_matter_in_which_pieces_it_comes() {
    let sound = sweep(10_000);
    let (_, packets) = encode(&sound, PICTURE);
    assert_eq!(packets.len(), 9);
    for piece in [1, 1024, 3_000, 10_000] {
        assert_eq!(encode(&sound, piece).1, packets, "{piece}");
    }
}

#[test]
fn it_keeps_to_the_rate() {
    // Nothing to leave out: each sample is another one.
    let mut n = 1_u32;
    let mut noise = || {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (n >> 8) as f32 / (1 << 24) as f32 - 0.5
    };
    let sound: Vec<Frame> = (0..96_000).map(|_| [noise(), noise()]).collect();
    let (_, packets) = encode(&sound, PICTURE);
    let bytes: usize = packets.iter().map(|packet| packet.data.len()).sum();
    let rate = bytes as f64 * 8.0 / (packets.len() as f64 * 1024.0 / f64::from(RATE));
    assert!((280_000.0..=320_000.0).contains(&rate), "{rate}");
}

#[test]
fn sound_that_is_too_loud_comes_out_cut() {
    let sound: Vec<Frame> = sweep(20_000).iter().map(|frame| frame.map(|side| side * 10.0)).collect();
    let (aac, packets) = encode(&sound, PICTURE);
    let cut: Vec<Frame> = sound.iter().map(|frame| frame.map(|side| side.clamp(-1.0, 1.0))).collect();
    let clear = clear(&cut, &decode(aac.config(), &packets), 0);
    assert!(clear > 15.0, "{clear} dB");
}

#[test]
fn the_decoder_hears_what_comes() {
    let (aac, _) = encode(&[], 1);
    // AAC-LC, 48 kHz, left and right.
    assert_eq!(aac.config(), [0x11, 0x90]);
}

#[test]
fn a_rate_of_nothing_is_refused() {
    let error = Aac::new(0, START).err().unwrap().to_string();
    assert!(error.starts_with("the AAC encoder: "), "{error}");
}
