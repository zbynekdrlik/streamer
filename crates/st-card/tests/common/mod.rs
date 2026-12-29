//! Pictures for the tests, and what the card made of them.

use std::sync::Arc;
use std::time::Duration;

use card_compute::ash::vk;
use card_compute::{Card, Job, Kit, Mapped, READING, UPLOADED};
use card_share::vulkan::Plane;
use st_card::{card_compute, card_share};
use st_picture::{Picture, Size};

/// More than any work here takes on a busy machine.
pub const LIMIT: Duration = Duration::from_secs(20);

/// Planes of a picture with everything in them: noise, steps from black to white, and flat parts.
pub struct Planes(Size, [Vec<u8>; 3]);

impl Planes {
    pub fn new(size: Size, is_halved: bool, seed: u32) -> Self {
        let mut noise = seed;
        let mut plane = |width: usize, height: usize| -> Vec<u8> {
            let mut sample = |x: usize, y: usize| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                match (x / 9 + y / 7 + seed as usize) % 3 {
                    0 => (noise >> 24) as u8,
                    1 => 255 * ((x + y) % 2) as u8,
                    _ => 90,
                }
            };
            (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| sample(x, y)).collect()
        };
        let (width, height) = (size.width(), size.height());
        let rows = if is_halved { height / 2 } else { height };
        Self(size, [plane(width, height), plane(width / 2, rows), plane(width / 2, rows)])
    }

    pub fn picture(&self) -> Picture<'_> {
        let Self(size, [y, u, v]) = self;
        Picture::new(*size, y, u, v).unwrap()
    }
}

/// Copies images back.
pub struct Copies {
    buffers: [(vk::Buffer, Mapped); 2],
    /// All of their memory is its.
    _kit: Kit,
}

impl Copies {
    pub fn of(card: &Arc<Card>, images: [Plane; 2]) -> Self {
        let mut kit = Kit::new(card);
        let buffers = images.map(|image| {
            let bytes = image.extent.width * image.extent.height;
            let bytes = if image.format == vk::Format::R8_UNORM { bytes } else { 2 * bytes };
            kit.system_buffer(bytes as usize, vk::BufferUsageFlags::TRANSFER_DST).unwrap()
        });
        Self { buffers, _kit: kit }
    }

    /// The images were drawn, and stay as they are until the job is done.
    pub fn record(&self, job: &Job, images: [Plane; 2]) {
        let whole =
            vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
        // SAFETY: everything is of this card and lives until the wait is over.
        unsafe {
            for (image, (buffer, _)) in images.iter().zip(&self.buffers) {
                let region = [vk::BufferImageCopy::default()
                    .image_subresource(whole)
                    .image_extent(image.extent.into())];
                let (from, layout) = (image.image, vk::ImageLayout::GENERAL);
                job.card().device().cmd_copy_image_to_buffer(job.commands(), from, layout, *buffer, &region);
            }
            job.barrier(UPLOADED, READING);
        }
    }

    pub fn read(&self, card: &Card, number: u64) -> [Vec<u8>; 2] {
        card.wait_for(0, number, LIMIT).unwrap();
        // SAFETY: the card is done with them.
        [0, 1].map(|n| unsafe { self.buffers[n].1.bytes() }.to_vec())
    }
}

pub fn first_wrong(drawn: &[u8], right: &[u8]) -> Option<usize> {
    assert_eq!(drawn.len(), right.len());
    drawn.iter().zip(right).position(|(drawn, right)| drawn != right)
}
