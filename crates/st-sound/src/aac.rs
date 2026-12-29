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
    /// Left and right in turns, less than a packet.
    waits: Vec<f64>,
    /// Where the first sample of the next packet belongs.
    next: i64,
}

impl Aac {
    /// `bits` in a second. The first sample that comes has the place `start`.
    pub fn new(bits: u32, start: i64) -> Result<Self, Error> {
        let encoder = StreamEncoder::new(EncoderConfig::new(RATE, 2, bits))?;
        let config = encoder.audio_specific_config()?;
        // A decoder gives out each packet's sound with the next one. So the first packet has what was before the start,
        // which is silence.
        let next = start - encoder.priming_samples() as i64;
        Ok(Self { encoder, config, waits: Vec::with_capacity(2 * LENGTH), next })
    }

    /// What a decoder has to know before the first packet (AudioSpecificConfig).
    pub fn config(&self) -> &[u8] {
        &self.config
    }

    /// Takes what comes next, and gives the packets that are full.
    pub fn write(&mut self, frames: &[Frame]) -> Result<Vec<Packet>, Error> {
        let mut packets = Vec::new();
        for frame in frames {
            self.waits.extend(frame.map(clean));
            if self.waits.len() == 2 * LENGTH {
                let at = self.next;
                self.next += LENGTH as i64;
                let data = self.encoder.encode_access_unit_f64(&self.waits);
                self.waits.clear();
                packets.push(Packet { at, data: data? });
            }
        }
        Ok(packets)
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
}
