use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use card_compute::ash::vk;
use card_compute::{Card, Error, Kit, Mapped};
use st_picture::{Error as Unusable, Picture, Size};

/// Memory for the pictures of the sources, of which each holds one.
#[derive(Clone)]
pub struct Shelf(Arc<Inner>);

struct Inner {
    size: Size,
    free: Mutex<Vec<Room>>,
    /// All of the memory is its, so it goes last.
    _kit: Kit,
}

struct Room {
    buffer: vk::Buffer,
    memory: Mapped,
}

/// A picture on the shelf. Its room is free again when the last one of these is gone.
#[derive(Clone)]
pub struct Held(Arc<Occupied>);

struct Occupied {
    /// Always there until it is dropped.
    room: Option<Room>,
    is_halved: bool,
    shelf: Arc<Inner>,
}

/// The picture was not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Full {
    #[error("there is no room for another picture")]
    NoRoom,
    #[error("a picture of {} x {} is not of the size of the broadcast, {} x {}", .0.width(), .0.height(), .1.width(), .1.height())]
    OtherSize(Size, Size),
}

impl Shelf {
    /// For so many pictures of this size.
    pub fn new(card: &Arc<Card>, size: Size, pictures: usize) -> Result<Self, Error> {
        let mut kit = Kit::new(card);
        let room = |_| {
            let (buffer, memory) = kit.system_buffer(longest(size), vk::BufferUsageFlags::TRANSFER_SRC)?;
            Ok(Room { buffer, memory })
        };
        let free = (0..pictures).map(room).collect::<Result<_, Error>>()?;
        Ok(Self(Arc::new(Inner { size, free: Mutex::new(free), _kit: kit })))
    }

    /// Copies a picture to a free room.
    pub fn keep(&self, picture: &Picture) -> Result<Held, Full> {
        if picture.size() != self.0.size {
            return Err(Full::OtherSize(picture.size(), self.0.size));
        }
        let mut room = self.0.free().pop().ok_or(Full::NoRoom)?;
        // SAFETY: the kit is in the shelf, which is here. The card reads a room only while somebody holds it, and nobody
        // did.
        let memory = unsafe { room.memory.bytes_mut() };
        let mut rest = memory;
        for plane in picture.planes() {
            let (here, after) = rest.split_at_mut(plane.len());
            here.copy_from_slice(plane);
            rest = after;
        }
        let (shelf, is_halved) = (Arc::clone(&self.0), picture.is_halved());
        Ok(Held(Arc::new(Occupied { room: Some(room), is_halved, shelf })))
    }
}

/// The bytes of a picture in 4:2:2. One in 4:2:0 has fewer.
pub(crate) fn longest(size: Size) -> usize {
    2 * size.width() * size.height()
}

impl Inner {
    fn free(&self) -> MutexGuard<'_, Vec<Room>> {
        self.free.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Held {
    pub(crate) fn buffer(&self) -> vk::Buffer {
        self.0.room.as_ref().map_or(vk::Buffer::null(), |room| room.buffer)
    }

    pub(crate) fn is_halved(&self) -> bool {
        self.0.is_halved
    }

    pub fn size(&self) -> Size {
        self.0.shelf.size
    }

    /// For the processor, which reads it as fast as any other memory.
    pub fn picture(&self) -> Result<Picture<'_>, Unusable> {
        let size = self.size();
        // SAFETY: the kit is in the shelf, which is here, and the card only reads a room.
        let bytes = self.0.room.as_ref().map_or(&[][..], |room| unsafe { room.memory.bytes() });
        let bright = size.width() * size.height();
        let coloured = if self.is_halved() { bright / 4 } else { bright / 2 };
        let planes = [0..bright, bright..bright + coloured, bright + coloured..bright + 2 * coloured];
        let [y, u, v] = planes.map(|plane| bytes.get(plane).unwrap_or_default());
        Picture::new(size, y, u, v)
    }
}

impl Drop for Occupied {
    fn drop(&mut self) {
        self.shelf.free().extend(self.room.take());
    }
}
