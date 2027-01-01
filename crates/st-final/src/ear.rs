use st_sound::{Frame, RATE};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::audio::{Channels, Position};
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::Packet;
use symphonia_core::units::{Duration, Timestamp};

/// Decodes the sound of one way, piece after piece.
pub struct Ear(AacDecoder);

impl Ear {
    /// For AAC-LC in two channels, which is all that streamer sends.
    pub fn new() -> Self {
        let sides = Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT);
        let mut how = AudioCodecParameters::new();
        how.for_codec(CODEC_ID_AAC).with_sample_rate(RATE).with_channels(sides);
        Self(AacDecoder::try_new(&how, &AudioDecoderOptions::default()).expect("it knows AAC-LC"))
    }

    /// None when nobody can hear it.
    pub fn hear(&mut self, data: Vec<u8>) -> Option<Vec<Frame>> {
        let packet = Packet::new(0, Timestamp::ZERO, Duration::ZERO, data);
        let mut samples = Vec::<f32>::new();
        self.0.decode(&packet).ok()?.copy_to_vec_interleaved(&mut samples);
        let (frames, rest) = samples.as_chunks();
        rest.is_empty().then(|| frames.to_vec())
    }
}
