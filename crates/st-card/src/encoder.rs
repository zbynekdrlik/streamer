use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::time::Duration;

use card_compute::ash::vk;
use card_compute::{Card, Choice, Features, Found, InUse, Wants, point};
use card_encode::vulkan::{
    CardEncoder, EncodeDevice, EncodeError, OwnPicture, Packet, Packets, Requirements,
};
use card_encode::{FrameRate, PixelFormat, Profile, Settings, Use};
use card_share::ShareName;
use card_share::vulkan::{CardDevice, CardError, Plane, REQUIRED_EXTENSIONS};
use st_picture::Size;

use crate::{Drawer, NoPage, Offer, Shown};

/// The program is drawn on this lane.
const PROGRAM: usize = 0;

/// One is drawn, one waits for the encoder and one is read by it.
const PLACES: usize = 3;

/// Longer than a drawing takes. After that the card hangs.
const PATIENCE: Duration = Duration::from_secs(1);

/// Something went wrong on the card, and it is of no use any more. Also letting go of it can take for ever then, so the
/// program had better leave at once (`std::process::exit`).
#[derive(Debug, thiserror::Error)]
pub enum Broken {
    #[error("the card does not draw: {0}")]
    Drawing(#[from] card_compute::Error),
    #[error("the card does not encode: {0}")]
    Encoding(#[from] EncodeError),
    #[error("the card does not share its pictures: {0}")]
    Sharing(#[from] CardError),
}

/// A card that draws on a queue of its own and encodes beside it.
pub struct Both {
    /// All encoders have this one: it keeps them out of each other's way on the queues.
    device: EncodeDevice,
    /// For pictures that other programs take from the card.
    sharing: CardDevice,
    // It goes last, everything here is of it.
    card: Arc<Card>,
    /// The family that takes the pictures over for the encoder.
    copies: u32,
}

impl Both {
    pub fn open(choice: &Choice) -> Result<Self, Broken> {
        let (mut copies, mut refused) = (0, None);
        let wants = |found: &Found| {
            // SAFETY: the card belongs to the instance, which the loader of the system made.
            let needs = match unsafe { Requirements::of(found.instance, found.physical) } {
                Ok(needs) => needs,
                Err(e) => {
                    tracing::warn!(card = found.name, "it does not encode: {e}");
                    refused = Some(e);
                    return None;
                }
            };
            // The one that draws is the encoder's, and an AMD card has no second queue there.
            let family = found.family(vk::QueueFlags::COMPUTE, vk::QueueFlags::GRAPHICS)?;
            copies = needs.copy_family;
            let full = vk::PhysicalDeviceYcbcr2Plane444FormatsFeaturesEXT::default();
            Some(Wants {
                others: vec![(needs.encode_family, 1), (needs.copy_family, 1)],
                extensions: needs.extensions.into_iter().chain(REQUIRED_EXTENSIONS).collect(),
                features: Features {
                    vulkan11: vk::PhysicalDeviceVulkan11Features::default().sampler_ycbcr_conversion(true),
                    more: vec![Box::new(full.ycbcr2plane444_formats(true))],
                    ..Features::default()
                },
                ..Wants::lanes(family, [1.0])
            })
        };
        // SAFETY: the extensions and features are those that `Requirements` names, each once.
        let card = match unsafe { Card::open(c"streamer", choice, wants) } {
            Ok(card) => Arc::new(card),
            Err(e @ card_compute::Error::NoCard { .. }) => return Err(refused.map_or(e.into(), Broken::from)),
            Err(e) => return Err(e.into()),
        };
        // SAFETY: the card was opened with what `Requirements` says. Nobody else has queue 0 of these two families, and
        // each encoder gets a clone of this one. Whoever has something made with it has the card too, which goes last.
        let device = unsafe { EncodeDevice::new(card.instance(), card.physical(), card.device(), 0)? };
        // SAFETY: the card was opened with the extensions that this needs and with Vulkan 1.3, whose semaphores count.
        // For the rest it is the same as above.
        let sharing = unsafe { CardDevice::new(card.instance(), card.physical(), card.device()) };
        let sharing = sharing?;
        Ok(Self { device, sharing, card, copies })
    }

    pub fn card(&self) -> &Arc<Card> {
        &self.card
    }

    pub fn sharing(&self) -> &CardDevice {
        &self.sharing
    }

    /// Offers the small picture for the page under this name, to the programs of this user and of the group with this
    /// number.
    pub fn offer(&self, sources: Size, name: &ShareName, group: Option<u32>) -> Result<Offer, NoPage> {
        Offer::new(&self.card, &self.sharing, PROGRAM, sources, name, group)
    }

    /// An encoder for a broadcast with so many bits a second, from sources of this size. What it makes comes out of the
    /// second one.
    pub fn encoder(&self, size: Size, bits: u32) -> Result<(Encoder, Encoded), Broken> {
        let card = &self.card;
        let drawer = Drawer::new(card, PROGRAM, size, PLACES, &[self.copies])?;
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
        let (encoder, packets) = CardEncoder::new(&self.device, settings)?;
        let encoder =
            Encoder { works: ManuallyDrop::new(Works { encoder, drawer }), turn: 0, read: [0; PLACES] };
        Ok((encoder, Encoded { packets, _card: Arc::clone(card) }))
    }
}

struct Works {
    // It goes first: it still reads what was drawn.
    encoder: CardEncoder,
    // It has the card, which goes last.
    drawer: Drawer,
}

/// Draws the picture of the broadcast and encodes it where it lies.
///
/// It holds the pictures that it got last, until it draws again in the same place: [`Encoder::HOLDS`] of them.
pub struct Encoder {
    /// Only the end takes them out.
    works: ManuallyDrop<Works>,
    turn: usize,
    /// When the encoder had read what was drawn in each place.
    read: [u64; PLACES],
}

impl Encoder {
    /// The most pictures of a [`Shelf`](crate::Shelf) that it holds at once, all of them in a fade.
    pub const HOLDS: usize = 2 * PLACES;

    /// Makes one picture. It waits when two are still being encoded, and with a card that hangs it can wait for ever:
    /// somebody else has to notice that.
    pub fn make(&mut self, number: i64, shown: Shown, is_key: bool) -> Result<(), Broken> {
        let turn = self.turn;
        self.turn = (turn + 1) % PLACES;
        let Works { encoder, drawer } = &mut *self.works;
        let read = point(encoder.timeline(), self.read[turn]);
        // SAFETY: the semaphore is of this card, and when it is reached the encoder has read the images of this place.
        // It goes with the encoder, whose end waits for the drawings.
        let drawn = unsafe { drawer.draw(turn, shown, &[read], PATIENCE)? };
        let planes = drawer.program(turn).map(|image| Plane {
            image: image.image,
            format: image.format,
            extent: image.extent,
        });
        let picture = OwnPicture { planes: &planes, after: Some((drawer.timeline(), drawn)) };
        // SAFETY: the images are of this device, in GENERAL and shared with the family of the encoder's queue. They are
        // drawn over only after it has read them, and the work that draws them is submitted.
        let encoded = unsafe { encoder.encode(picture, number, is_key)? };
        self.read[turn] = encoded.read;
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: nobody uses them after this.
        let works = unsafe { ManuallyDrop::take(&mut self.works) };
        let card = Arc::clone(works.drawer.card());
        // A drawing whose picture was refused still waits for the encoder's semaphore.
        InUse::new(&card, PROGRAM, works).let_go(PATIENCE);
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
