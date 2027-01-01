use std::sync::Arc;

use card_compute::ash::vk;
use card_compute::{Card, Image, Job, point};
use card_share::vulkan::{CardDevice, CardError, CardWriter, Drawing};
use card_share::{MIN_SLOTS, PixelFormat, ShareName, ShareSpec};
use st_picture::{Page, Size};

use crate::{Held, Pager};

/// The page has no picture any more. The broadcast does not need it.
#[derive(Debug, thiserror::Error)]
pub enum NoPage {
    #[error(transparent)]
    Drawing(#[from] card_compute::Error),
    #[error(transparent)]
    Sharing(#[from] CardError),
}

/// Gives the small picture to the program that encodes it for the page, on the card and only while it takes it.
pub struct Offer {
    // It waits for its last picture, and goes before the card.
    writer: CardWriter,
    pager: Pager,
}

impl Offer {
    /// So many pictures it holds until it draws again: one of each source.
    pub const HOLDS: usize = 4;

    /// Draws on this lane of the card. `sharing` is of the same one.
    pub(crate) fn new(
        card: &Arc<Card>,
        sharing: &CardDevice,
        lane: usize,
        sources: Size,
        name: &ShareName,
        group: Option<u32>,
    ) -> Result<Self, NoPage> {
        let pager = Pager::new(card, lane, sources)?;
        let size =
            Page::size(sources).map_err(|_| card_compute::Error::Wrong("a small picture of such a size"))?;
        let [width, height] = [size.width(), size.height()].map(|side| side as u32);
        let spec = ShareSpec { width, height, format: PixelFormat::Yuv420, slots: MIN_SLOTS };
        Ok(Self { writer: CardWriter::bind(sharing, name, &spec, group)?, pager })
    }

    /// Whether somebody takes the picture.
    pub fn is_seen(&self) -> bool {
        self.writer.readers() > 0
    }

    /// Draws the picture that is due at this time, in ns since 1970, unless the card is still busy with the last one.
    /// `preview` is the number of the source that is large in it. Says whether it did.
    pub fn show(&mut self, sources: [Held; 4], preview: usize, due_ns: i64) -> Result<bool, NoPage> {
        let Self { writer, pager } = self;
        let drawing = writer.begin();
        let family = pager.card().family();
        let copied = |job: &Job, images: &[Image; 2]| copy(job, images, writer, &drawing, family);
        let signals = [point(writer.timeline(), drawing.signal())];
        // SAFETY: the images are only read. The writer lives until its last picture is done, and it gave this value only
        // for this drawing.
        let is_drawn = unsafe { pager.draw(sources, preview, copied, &signals)? }.is_some();
        if is_drawn {
            writer.commit(drawing, due_ns)?;
        }
        Ok(is_drawn)
    }
}

/// Copies the picture to the images that the others see.
fn copy(job: &Job, images: &[Image; 2], writer: &CardWriter, drawing: &Drawing, family: u32) {
    let whole = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
    // SAFETY: the images are of this card and of the same size in pairs, all are in `GENERAL`, and the commands are
    // recorded for a queue of this family.
    unsafe {
        writer.record_begin(job.commands(), drawing);
        for (from, to) in images.iter().zip(drawing.planes()) {
            let layout = vk::ImageLayout::GENERAL;
            let region = [vk::ImageCopy::default()
                .src_subresource(whole)
                .dst_subresource(whole)
                .extent(from.extent.into())];
            let device = job.card().device();
            device.cmd_copy_image(job.commands(), from.image, layout, to.image, layout, &region);
        }
        writer.record_end(job.commands(), drawing, family);
    }
}
