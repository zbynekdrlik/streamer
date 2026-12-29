use std::sync::Arc;
use std::time::Duration;

use card_compute::ash::vk;
use card_compute::{Bound, Card, DRAWING, DRAWN, Error, Image, InUse, Job, Kit, Pass, UPLOADED, USING};
use st_picture::{Page, Seen, Size};

use crate::shelf::{Held, longest};

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/page.spv"));

/// So long the end waits for the card before it leaves that to a thread.
const PATIENCE: Duration = Duration::from_secs(1);

/// Bytes of the shader's settings.
const SETTINGS: u32 = 28;

/// Makes the small picture for the page: what goes out, the preview, and all sources. Nobody waits for it: a page can do
/// without a picture now and then, so there is only one place.
pub struct Pager {
    card: Arc<Card>,
    lane: usize,
    sources: Size,
    pass: Pass,
    commands: vk::CommandBuffer,
    pictures: vk::Buffer,
    page: [Image; 2],
    /// What the card reads until the work with this number is done.
    held: Option<[Held; 4]>,
    drawn: u64,
    /// Everything on the card is its.
    kit: Kit,
}

impl Pager {
    /// Draws on this lane of the card. The width and the height of the sources can be divided by twelve.
    pub fn new(card: &Arc<Card>, lane: usize, sources: Size) -> Result<Self, Error> {
        let size = Page::size(sources).map_err(|_| Error::Wrong("a small picture of such a size"))?;
        let mut kit = Kit::new(card);
        let commands = kit.command_buffers(1)?[0];
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let pictures = kit.card_buffer(4 * longest(sources), usage)?;
        let [width, height] = [size.width(), size.height()].map(|side| side as u32);
        let mut image = |format, extent| kit.image(format, extent, vk::ImageUsageFlags::TRANSFER_SRC, &[]);
        let page = [
            image(vk::Format::R8_UNORM, vk::Extent2D { width, height })?,
            image(vk::Format::R8G8_UNORM, vk::Extent2D { width: width / 2, height: height / 2 })?,
        ];
        let bound = [[Bound::from(pictures), page[0].into(), page[1].into()]];
        // SAFETY: the shader is naga's and was checked by it. It has these three bindings and 28 bytes of settings, and
        // uses only what `card-compute` turns on. All of them are of this kit, which goes together with the pass.
        let pass = unsafe { Pass::new(&mut kit, SHADER, SETTINGS, &bound)? };
        let card = Arc::clone(card);
        Ok(Self { card, lane, sources, pass, commands, pictures, page, held: None, drawn: 0, kit })
    }

    pub(crate) fn card(&self) -> &Arc<Card> {
        &self.card
    }

    /// Draws the four sources, and the large ones of them. `then` records what is to be done with the images after that, which are in the
    /// layout `GENERAL`. Gives the number of the work on the lane, or none when the card is not done with the last one:
    /// then this one is left out.
    ///
    /// # Panics
    ///
    /// When a picture has another size, or `seen` names a fifth one.
    ///
    /// # Safety
    ///
    /// - `then` only reads the images, and what else it uses lives until the work is done.
    /// - `signals` are of this card, live as long, and nobody else signals these values.
    pub unsafe fn draw(
        &mut self,
        sources: [Held; 4],
        seen: &Seen,
        then: impl FnOnce(&Job, &[Image; 2]),
        signals: &[vk::SemaphoreSubmitInfo],
    ) -> Result<Option<u64>, Error> {
        if !self.card.is_done(self.lane, self.drawn)? {
            return Ok(None);
        }
        let (second, share) = seen.fade.map_or((seen.first, 0), |(second, share)| (second, share.part()));
        let large = [seen.first, second, seen.preview];
        assert!(large.iter().all(|source| *source < sources.len()), "there is no such source");
        assert!(sources.iter().all(|held| held.size() == self.sources), "a picture of another size");
        let halved = sources.iter().enumerate().map(|(n, held)| u32::from(held.is_halved()) << n).sum();
        let [width, height] = [self.sources.width(), self.sources.height()].map(|side| side as u32);
        let [first, second, preview] = large.map(|source| source as u32);
        let settings = [width, height, first, second, preview, share, halved].map(u32::to_ne_bytes);
        let page = self.page[0].extent;
        let groups = [page.width.div_ceil(8), page.height.div_ceil(8)];
        // SAFETY: the card is done with the commands, the buffer and the images. The sources are as long as the copies;
        // they are held until the work is done. The caller answers for the rest.
        let drawn = unsafe {
            let job = Job::begin(&self.card, self.commands, None)?;
            for (n, held) in sources.iter().enumerate() {
                let bytes = longest(self.sources) as u64;
                let copy = [vk::BufferCopy::default().dst_offset(n as u64 * bytes).size(bytes)];
                self.card.device().cmd_copy_buffer(job.commands(), held.buffer(), self.pictures, &copy);
            }
            job.barrier(UPLOADED, DRAWING);
            job.renew(&self.page, DRAWING);
            self.pass.record(&job, 0, settings.as_flattened(), groups);
            job.barrier(DRAWN, USING);
            then(&job, &self.page);
            job.submit(self.lane, &[], signals)?
        };
        (self.held, self.drawn) = (Some(sources), drawn);
        Ok(Some(drawn))
    }
}

impl Drop for Pager {
    fn drop(&mut self) {
        // The pictures that the card reads go before the memory.
        let things = (self.held.take(), self.kit.take());
        InUse::new(&self.card, self.lane, things).let_go(PATIENCE);
    }
}
