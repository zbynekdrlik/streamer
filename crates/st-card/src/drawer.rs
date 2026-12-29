use std::sync::Arc;
use std::time::Duration;

use card_compute::ash::vk;
use card_compute::{Bound, Card, DRAWING, DRAWN, Error, Image, InUse, Job, Kit, Pass, UPLOADED, USING};
use st_picture::{Share, Size};

use crate::shelf::{Held, longest};

/// What is to be drawn: a picture, or a fade between two.
#[derive(Clone)]
pub struct Shown {
    pub first: Held,
    pub fade: Option<(Held, Share)>,
}

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/program.spv"));

/// So long the end waits for the card before it leaves that to a thread.
const PATIENCE: Duration = Duration::from_secs(1);

/// Bytes of the shader's settings.
const SETTINGS: u32 = 16;

/// Makes the picture for the encoder. It has a few places, so that one can be drawn while the encoder still reads the
/// one before it.
pub struct Drawer {
    card: Arc<Card>,
    lane: usize,
    size: Size,
    pass: Pass,
    places: Vec<Place>,
    /// Everything on the card is its.
    kit: Kit,
}

struct Place {
    commands: vk::CommandBuffer,
    /// The pictures of the sources on the card.
    sources: [vk::Buffer; 2],
    program: [Image; 2],
    /// What the card reads until the work with this number is done.
    held: Option<Shown>,
    drawn: u64,
}

impl Drawer {
    /// Draws on this lane of the card. `readers` are the queue families that read the images beside that of the lane.
    pub fn new(
        card: &Arc<Card>,
        lane: usize,
        size: Size,
        places: usize,
        readers: &[u32],
    ) -> Result<Self, Error> {
        let mut kit = Kit::new(card);
        let commands = kit.command_buffers(places)?;
        let [width, height] = [size.width(), size.height()].map(|side| side as u32);
        let mut place = |commands| {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            let bytes = longest(size).next_multiple_of(4);
            let sources = [kit.card_buffer(bytes, usage)?, kit.card_buffer(bytes, usage)?];
            let mut image =
                |format, extent| kit.image(format, extent, vk::ImageUsageFlags::TRANSFER_SRC, readers);
            let bright = vk::Extent2D { width: 2 * width, height: 2 * height };
            let program = [
                image(vk::Format::R8_UNORM, bright)?,
                image(vk::Format::R8G8_UNORM, vk::Extent2D { width, height })?,
            ];
            Ok(Place { commands, sources, program, held: None, drawn: 0 })
        };
        let places = commands.into_iter().map(&mut place).collect::<Result<Vec<_>, Error>>()?;
        let bound = |Place { sources: [first, second], program: [bright, colour], .. }: &Place| {
            [Bound::from(*first), (*second).into(), (*bright).into(), (*colour).into()]
        };
        let bound: Vec<_> = places.iter().map(bound).collect();
        // SAFETY: the shader is naga's and was checked by it. One known fault of naga's is in it, which no driver minds:
        // `scripts/card_validated.sh`. It has these four bindings and 16 bytes of settings, and
        // uses only what `card-compute` turns on. All of them are of this kit, which goes together with the pass.
        let pass = unsafe { Pass::new(&mut kit, SHADER, SETTINGS, &bound)? };
        Ok(Self { card: Arc::clone(card), lane, size, pass, places, kit })
    }

    /// Draws into the images of a place, when the card is done with what was drawn there before and with `waits`. Gives
    /// the number of the work on the lane.
    ///
    /// # Panics
    ///
    /// When a picture has another size.
    ///
    /// # Safety
    ///
    /// `waits` are semaphores of this card, and they live until this work is done. When they are reached, nobody reads
    /// the images of the place any more.
    pub unsafe fn draw(
        &mut self,
        place: usize,
        shown: Shown,
        waits: &[vk::SemaphoreSubmitInfo],
        patience: Duration,
    ) -> Result<u64, Error> {
        let here = &mut self.places[place];
        self.card.wait_for(self.lane, here.drawn, patience)?;
        let (second, share) = match &shown.fade {
            Some((second, share)) => (Some(second), share.part()),
            None => (None, 0),
        };
        let pictures = [Some(&shown.first), second];
        assert!(pictures.iter().flatten().all(|held| held.size() == self.size), "a picture of another size");
        let halved =
            pictures.iter().enumerate().map(|(n, held)| u32::from(held.is_some_and(Held::is_halved)) << n);
        let sides = [self.size.width(), self.size.height()].map(|side| side as u32);
        let settings = [sides[0], sides[1], share, halved.sum()].map(u32::to_ne_bytes);
        let whole = [vk::BufferCopy::default().size(longest(self.size) as u64)];
        // SAFETY: the card is done with the commands and the buffers of this place, and the caller answers for the
        // images. The sources are as long as the copies; they are held until the work is done.
        let drawn = unsafe {
            let job = Job::begin(&self.card, here.commands, None)?;
            for (held, to) in pictures.iter().zip(here.sources) {
                if let Some(held) = held {
                    self.card.device().cmd_copy_buffer(job.commands(), held.buffer(), to, &whole);
                }
            }
            job.barrier(UPLOADED, DRAWING);
            job.renew(&here.program, DRAWING);
            self.pass.record(&job, place, settings.as_flattened(), sides.map(|side| side.div_ceil(8)));
            job.barrier(DRAWN, USING);
            job.submit(self.lane, waits, &[])?
        };
        (here.held, here.drawn) = (Some(shown), drawn);
        Ok(drawn)
    }

    /// It reaches the number of a work when that is done.
    pub fn timeline(&self) -> vk::Semaphore {
        self.card.timeline(self.lane)
    }

    pub(crate) fn card(&self) -> &Arc<Card> {
        &self.card
    }

    /// The brightness and the colour of a place, in the layout `GENERAL`.
    pub fn program(&self, place: usize) -> &[Image; 2] {
        &self.places[place].program
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        // The pictures that the card reads go before the memory of the drawer.
        let things = (std::mem::take(&mut self.places), self.kit.take());
        InUse::new(&self.card, self.lane, things).let_go(PATIENCE);
    }
}
