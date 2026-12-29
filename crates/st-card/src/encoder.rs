use std::sync::Arc;
use std::time::Duration;

use card_compute::ash::vk;
use card_compute::{Card, Choice, Features, Found, Wants, point};
use card_encode::vulkan::{
    CardEncoder, EncodeDevice, EncodeError, OwnPicture, Packet, Packets, Requirements,
};
use card_encode::{FrameRate, PixelFormat, Profile, Settings, Use};
use card_share::vulkan::Plane;
use st_picture::Size;

use crate::{Drawer, Shown};

/// The program is drawn on this lane.
const PROGRAM: usize = 0;

/// One is drawn, one waits for the encoder and one is read by it.
const PLACES: usize = 3;

/// Longer than anything here takes. After that the card hangs.
const PATIENCE: Duration = Duration::from_secs(1);

/// Something went wrong on the card. It is of no use any more.
#[derive(Debug, thiserror::Error)]
pub enum Broken {
    #[error("the card does not draw: {0}")]
    Drawing(#[from] card_compute::Error),
    #[error("the card does not encode: {0}")]
    Encoding(#[from] EncodeError),
}

/// A card that draws on a queue of its own and encodes beside it.
pub struct Both {
    card: Arc<Card>,
    /// The family that takes the pictures over for the encoder.
    copies: u32,
}

impl Both {
    pub fn open(choice: &Choice) -> Result<Self, Broken> {
        let mut copies = 0;
        let wants = |found: &Found| {
            // SAFETY: the card belongs to the instance, which the loader of the system made.
            let needs = unsafe { Requirements::of(found.instance, found.physical) };
            let needs =
                needs.inspect_err(|e| tracing::warn!(card = found.name, "it does not encode: {e}")).ok()?;
            // The one that draws is the encoder's, and an AMD card has no second queue there.
            let family = found.family(vk::QueueFlags::COMPUTE, vk::QueueFlags::GRAPHICS)?;
            copies = needs.copy_family;
            let full = vk::PhysicalDeviceYcbcr2Plane444FormatsFeaturesEXT::default();
            Some(Wants {
                others: vec![(needs.encode_family, 1), (needs.copy_family, 1)],
                extensions: needs.extensions,
                features: Features {
                    vulkan11: vk::PhysicalDeviceVulkan11Features::default().sampler_ycbcr_conversion(true),
                    more: vec![Box::new(full.ycbcr2plane444_formats(true))],
                    ..Features::default()
                },
                ..Wants::lanes(family, [1.0])
            })
        };
        // SAFETY: the extensions and features are those that `Requirements` names, each once.
        let card = unsafe { Card::open(c"streamer", choice, wants)? };
        Ok(Self { card: Arc::new(card), copies })
    }

    pub fn card(&self) -> &Arc<Card> {
        &self.card
    }

    /// An encoder for a broadcast with so many bits a second, from sources of this size. What it makes comes out of the
    /// second one.
    pub fn encoder(&self, size: Size, bits: u32) -> Result<(Encoder, Encoded), Broken> {
        let card = &self.card;
        let drawer = Drawer::new(card, PROGRAM, size, PLACES, &[self.copies])?;
        // SAFETY: the card was opened with what `Requirements` says, its queue 0 of both families is this device's
        // alone, and whoever has something made with it has the card too.
        let device = unsafe { EncodeDevice::new(card.instance(), card.physical(), card.device(), 0)? };
        let settings = Settings {
            profile: Profile::H264High,
            input: PixelFormat::Yuv420,
            width: 2 * size.width() as u32,
            height: 2 * size.height() as u32,
            frame_rate: FrameRate { pictures: 30, seconds: 1 },
            rate: bits,
            highest_rate: bits,
            purpose: Use::Live,
        };
        let (encoder, packets) = CardEncoder::new(&device, settings)?;
        let encoder = Encoder { encoder, _device: device, drawer, turn: 0, read: [0; PLACES] };
        Ok((encoder, Encoded { packets, _card: Arc::clone(card) }))
    }
}

/// Draws the picture of the broadcast and encodes it where it lies.
pub struct Encoder {
    // It goes first: it still reads what was drawn.
    encoder: CardEncoder,
    _device: EncodeDevice,
    // It has the card, which goes last.
    drawer: Drawer,
    turn: usize,
    /// When the encoder had read what was drawn in each place.
    read: [u64; PLACES],
}

impl Encoder {
    /// Makes one picture. It waits when two are still being encoded.
    pub fn make(&mut self, number: i64, shown: Shown, is_key: bool) -> Result<(), Broken> {
        let turn = self.turn;
        self.turn = (turn + 1) % PLACES;
        let read = point(self.encoder.timeline(), self.read[turn]);
        // SAFETY: the semaphore is of this card, and when it is reached the encoder has read the images of this place.
        let drawn = unsafe { self.drawer.draw(turn, shown, &[read], PATIENCE)? };
        let planes = self.drawer.program(turn).map(|image| Plane {
            image: image.image,
            format: image.format,
            extent: image.extent,
        });
        let picture = OwnPicture { planes: &planes, after: Some((self.drawer.timeline(), drawn)) };
        // SAFETY: the images are of this device, in GENERAL and shared with the family of the encoder's queue. They are
        // drawn over only after it has read them, and the work that draws them is submitted.
        let encoded = unsafe { self.encoder.encode(picture, number, is_key)? };
        self.read[turn] = encoded.read;
        Ok(())
    }
}

/// What the encoder made, picture by picture.
pub struct Encoded {
    packets: Packets,
    // After the packets, which are of this card.
    _card: Arc<Card>,
}

impl Encoded {
    /// The next picture, with the number it was made with as its time. None if it is not there in this time.
    pub fn next(&mut self, within: Duration) -> Result<Option<Packet>, EncodeError> {
        self.packets.next_packet(within)
    }
}
