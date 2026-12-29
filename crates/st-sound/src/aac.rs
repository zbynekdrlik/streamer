use oxideav_aac::encoder::{EncoderConfig, StreamEncoder};

use crate::{Frame, RATE};

/// Samples in one packet, for each side.
const LENGTH: usize = 1024;

/// The sound was not encoded.
#[derive(Debug, thiserror::Error)]
#[error("the AAC encoder: {0}")]
pub struct Error(#[from] oxideav_aac::Error);

/// A piece of the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Where the first of its samples belongs, in the places that [`Aac::new`] began to count.
    pub at: i64,
    /// An access unit without a header.
    pub data: Vec<u8>,
}

/// Makes AAC-LC out of sound that goes on without a hole.
pub struct Aac {
    encoder: StreamEncoder,
    config: Vec<u8>,
    cutter: Cutter,
}

impl Aac {
    /// `bits` in a second. The first sample that comes has the place `start`.
    pub fn new(bits: u32, start: i64) -> Result<Self, Error> {
        let encoder = StreamEncoder::new(EncoderConfig::new(RATE, 2, bits))?;
        let config = encoder.audio_specific_config()?;
        // A decoder gives out each packet's sound with the next one. So the first packet has what was before the start,
        // which is silence.
        let next = start - encoder.priming_samples() as i64;
        Ok(Self { encoder, config, cutter: Cutter { waits: Vec::new(), next } })
    }

    /// What a decoder has to know before the first packet (AudioSpecificConfig).
    pub fn config(&self) -> &[u8] {
        &self.config
    }

    /// Takes what comes next, all of it, and gives the packets that are full. One that could not be encoded is a hole:
    /// the one after it still has wrong sound, and all others are in their places.
    pub fn write(&mut self, frames: &[Frame]) -> Vec<Result<Packet, Error>> {
        self.cutter.write(frames, |samples| Ok(self.encoder.encode_access_unit_f64(samples)?))
    }
}

/// Cuts the sound into pieces for the encoder and knows their places.
struct Cutter {
    /// Left and right in turns, less than a packet.
    waits: Vec<f64>,
    /// Where the first sample of the next packet belongs.
    next: i64,
}

impl Cutter {
    fn write(
        &mut self,
        frames: &[Frame],
        mut encode: impl FnMut(&[f64]) -> Result<Vec<u8>, Error>,
    ) -> Vec<Result<Packet, Error>> {
        self.waits.extend(frames.iter().flat_map(|frame| frame.map(clean)));
        let (full, rest) = self.waits.as_chunks::<{ 2 * LENGTH }>();
        let mut packets = Vec::new();
        for samples in full {
            let at = self.next;
            packets.push(encode(samples).map(|data| Packet { at, data }));
            self.next += LENGTH as i64;
        }
        self.waits = rest.to_vec();
        packets
    }
}

/// No louder than there is room for, and silence for what is no number, as in OBS.
fn clean(sample: f32) -> f64 {
    if sample.is_nan() { 0.0 } else { f64::from(sample.clamp(-1.0, 1.0)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_loud_is_cut() {
        let samples = [0.0, -0.25, 1.5, -7.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        assert_eq!(samples.map(clean), [0.0, -0.25, 1.0, -1.0, 1.0, -1.0, 0.0]);
    }

    #[test]
    fn a_packet_that_fails_is_only_a_hole() {
        let mut cutter = Cutter { waits: Vec::new(), next: -1024 };
        let mut n = 0;
        let sound: Vec<Frame> = (0..5000).map(|n| [n as f32 / 5000.0, 0.0]).collect();
        let mut packets = Vec::new();
        for piece in sound.chunks(2500) {
            packets.extend(cutter.write(piece, |samples| {
                n += 1;
                match n {
                    2 => Err(oxideav_aac::Error::NotImplemented.into()),
                    // The number of its first sample.
                    _ => Ok(((samples[0] * 5000.0).round() as u16).to_be_bytes().into()),
                }
            }));
        }
        let packets: Vec<_> =
            packets.into_iter().map(|packet| packet.ok().map(|it| (it.at, it.data))).collect();
        let good = |n: u16| Some((i64::from(n) - 1024, n.to_be_bytes().to_vec()));
        assert_eq!(packets, [good(0), None, good(2048), good(3072)]);
        assert_eq!((cutter.waits.len(), cutter.next), (2 * (5000 - 4096), 3072));
    }
}
